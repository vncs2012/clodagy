#!/usr/bin/python3
"""Check the local Clodagy .deb using an isolated dpkg database and installation root."""

import argparse
import filecmp
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def check(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def package_version(deb):
    assert check("dpkg-deb", "-f", deb, "Package") == "clodagy"
    assert check("dpkg-deb", "-f", deb, "Architecture") == "amd64"
    version = check("dpkg-deb", "-f", deb, "Version")
    assert re.fullmatch(r"\d+\.\d+\.\d+", version)
    return version


def dependency_names(deb):
    depends = check("dpkg-deb", "-f", deb, "Depends")
    names = [entry.strip().split()[0] for entry in depends.split(",")]
    assert all(re.fullmatch(r"lib[a-z0-9.+-]+|zlib1g", name) for name in names)
    return names


def verify_copyright(docs):
    """O Ubuntu Base preserva copyright ao excluir o restante de /usr/share/doc."""
    combined = (docs / "copyright").read_bytes()
    files = [
        "LICENSE.md", "LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_NOTICES.md",
        "ai-memory.LICENSE",
    ]
    notices = [docs / name for name in files]
    notices.extend(p for p in (docs / "licenses").rglob("*") if p.is_file())
    for notice in notices:
        title = f"=== {notice.relative_to(docs)} ===\n\n".encode()
        assert title + notice.read_bytes() in combined, f"Aviso incompleto: {notice}"


def validate(base, deb, archive, upgrade_from=None):
    def verify_control_files(package, output):
        check("dpkg-deb", "-e", package, output)
        # This verifier is for our locally built, script-free releases only.
        assert {p.name for p in output.iterdir()} <= {"control", "md5sums"}

    verify_control_files(deb, base / "control-new")
    if upgrade_from:
        verify_control_files(upgrade_from, base / "control-previous")
    version = package_version(deb)
    previous_version = package_version(upgrade_from) if upgrade_from else None
    if previous_version:
        newer = subprocess.run(
            ["dpkg", "--compare-versions", previous_version, "lt", version]
        )
        assert newer.returncode == 0, (
            f"A versão anterior {previous_version} deve ser menor que {version}."
        )
    depends = check("dpkg-deb", "-f", deb, "Depends")
    packaged = base / "reference"
    bundle = base / "bundled-ai-memory"
    previous_binary = None
    if upgrade_from:
        previous_root = base / "previous-root"
        previous_root.mkdir()
        check("dpkg-deb", "-x", upgrade_from, previous_root)
        previous_binary = previous_root / "usr/bin/clodagy"
        assert previous_binary.is_file()
    with tarfile.open(archive) as tar:
        package = f"clodagy-{version}-linux-x86_64"
        for relative, local in (
            ("clodagy", packaged),
            ("lib/clodagy/ai-memory", bundle),
            ("lib/clodagy/ai-memory.LICENSE", base / "ai-memory.LICENSE"),
        ):
            member = tar.getmember(f"{package}/{relative}")
            assert member.isfile()
            with tar.extractfile(member) as src, local.open("wb") as dst:
                shutil.copyfileobj(src, dst)
            local.chmod(member.mode & 0o777)
    root = base / "root"
    admin = root / "var/lib/dpkg"
    for sub in ("updates", "info", "triggers", "parts"):
        (admin / sub).mkdir(parents=True, exist_ok=True)
    # Mirror installed dependency versions locally. Neither actions nor locks
    # below ever target the host package database or its filesystem paths.
    deps = set(dependency_names(deb))
    assert "zlib1g" in deps
    if upgrade_from:
        deps.update(dependency_names(upgrade_from))
    paragraphs = []
    for name in sorted(deps):
        package = f"{name}:amd64"
        paragraphs.append(check("dpkg-query", "--status", package))
        listing = Path("/var/lib/dpkg/info") / f"{package}.list"
        if not listing.exists():
            listing = listing.with_name(f"{name}.list")
        shutil.copyfile(listing, admin / "info" / listing.name)
    (admin / "status").write_text("\n\n".join(paragraphs) + "\n")
    home = root / "home/test"
    config = home / ".config/clodagy/workspace.json"
    config.parent.mkdir(parents=True)
    config.write_text('{"version":3,"projects":[]}')
    env = dict(HOME=str(home), PATH="/usr/sbin:/usr/bin:/sbin:/bin", LC_ALL="C.UTF-8")
    cmd = [
        "fakeroot",
        "--",
        "dpkg",
        f"--root={root}",
        f"--admindir={admin}",
        f"--log={base / 'dpkg.log'}",
        "--no-triggers",
    ]
    binary = root / "usr/bin/clodagy"
    memory = root / "usr/lib/clodagy/ai-memory"
    desktop = root / "usr/share/applications/clodagy.desktop"
    icon = root / "usr/share/pixmaps/clodagy.png"
    docs = root / "usr/share/doc/clodagy"

    def verify_installed(expected_version, reference):
        assert (
            check(
                "dpkg-query",
                f"--admindir={admin}",
                "-W",
                "-f=${Status}",
                "clodagy",
                env=env,
            )
            == "install ok installed"
        )
        installed_version = check(
            "dpkg-query",
            f"--admindir={admin}",
            "-W",
            "-f=${Version}",
            "clodagy",
            env=env,
        )
        assert installed_version == expected_version
        assert filecmp.cmp(binary, reference, shallow=False)
        assert check(binary, "--help", env=env).splitlines()[0] == f"Clodagy {expected_version}"
        assert config.read_text() == '{"version":3,"projects":[]}'

    if upgrade_from:
        check(*cmd, "--install", upgrade_from, env=env)
        verify_installed(previous_version, previous_binary)

    for _ in range(2):
        check(*cmd, "--install", deb, env=env)
        verify_installed(version, packaged)
        assert filecmp.cmp(memory, bundle, shallow=False)
        memory_version = check(memory, "--version", env=env).removeprefix("ai-memory ")
        assert re.fullmatch(r"\d+\.\d+\.\d+", memory_version)
        notices = docs / "licenses/third-party" / f"ai-memory-{memory_version}" / "RUST-DEPENDENCIES.txt"
        assert notices.is_file() and f"ai-memory {memory_version} |" in notices.read_text()
        assert filecmp.cmp(docs / "ai-memory.LICENSE", base / "ai-memory.LICENSE", shallow=False)
        verify_copyright(docs)
        versions = re.findall(
            r"GLIBC_(\d+\.\d+(?:\.\d+)?)",
            check("readelf", "--version-info", binary, memory),
        )
        required = max(versions, key=lambda v: tuple(map(int, v.split("."))))
        assert f"libc6 (>= {required})" in depends
        check("desktop-file-validate", desktop)
        assert "Exec=clodagy" in desktop.read_text().splitlines()
        assert filecmp.cmp(icon, ROOT / "assets/clodagy.png", shallow=False)
        assert (docs / "README.md").is_file()
        assert (docs / "docs" / f"VALIDACAO-{version}.md").is_file()
    sha = hashlib.sha256(binary.read_bytes()).hexdigest()
    check(*cmd, "--purge", "clodagy", env=env)
    assert not any(p.exists() for p in [binary, memory, desktop, icon, docs])
    assert config.read_text() == '{"version":3,"projects":[]}'
    print(f"OK. Clodagy {version}, glibc {required}, SHA256 do executável {sha}.")
    if previous_version:
        print(f"Atualização testada: {previous_version} → {version}.")
    print("Instalação, reinstalação, ai-memory, menu, ícone, guia, remoção e perfil preservado.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("deb", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument(
        "--upgrade-from",
        type=Path,
        metavar="PREVIOUS.deb",
        help="instala primeiro um .deb local anterior e verifica a atualização",
    )
    args = parser.parse_args()
    if not __debug__:
        parser.error("Execute sem -O ou PYTHONOPTIMIZE para ativar as verificações.")
    if os.geteuid() == 0:
        parser.error("Execute sem sudo e com os artefatos gerados por este projeto.")
    with tempfile.TemporaryDirectory(prefix="clodagy-dpkg-") as tmp:
        validate(
            Path(tmp),
            args.deb.resolve(strict=True),
            args.archive.resolve(strict=True),
            args.upgrade_from.resolve(strict=True) if args.upgrade_from else None,
        )
