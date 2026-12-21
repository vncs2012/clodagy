#!/usr/bin/env python3
"""Render the Linux runtime notices reported by cargo-about 0.9.3."""

import argparse
import hashlib
import json
from pathlib import Path
import sys


ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--root", type=Path, default=ROOT)
parser.add_argument("--name", default="Clodagy")
args = parser.parse_args()
report = json.load(sys.stdin)
lock = hashlib.sha256((args.root / "Cargo.lock").read_bytes()).hexdigest()
manifest = hashlib.sha256((args.root / "Cargo.toml").read_bytes()).hexdigest()
crates = sorted(
    (item["package"] for item in report["crates"] if item["package"]["source"]),
    key=lambda crate: (crate["name"], crate["version"]),
)
covered = set()
print(f"Cargo.lock SHA-256: {lock}")
print(f"Cargo.toml SHA-256: {manifest}")
print(f"{args.name} | Linux x86-64 | {len(crates)} dependências Rust de runtime")
print("Atribuições geradas com cargo-about 0.9.3 e os arquivos de origem dos crates.")
print()
for license in report["licenses"]:
    users = sorted(
        (entry["crate"] for entry in license["used_by"] if entry["crate"]["source"]),
        key=lambda crate: (crate["name"], crate["version"]),
    )
    if not users:
        continue
    print(f"=== {license['id']} ===")
    for crate in users:
        covered.add(crate["id"])
        print(f"{crate['name']} {crate['version']}")
    print()
    print(license["text"].rstrip())
    print()

missing = {crate["id"] for crate in crates} - covered
if missing:
    sys.exit(f"Dependências sem texto de licença: {', '.join(sorted(missing))}")

for crate in crates:
    print(f"=== Origem: {crate['name']} {crate['version']} ===")
    if crate["authors"]:
        print("; ".join(crate["authors"]))
    if crate["repository"]:
        print(crate["repository"])
    root = Path(crate["manifest_path"]).parent
    for file in sorted(root.iterdir()):
        stem = file.stem.lower()
        if file.is_file() and (stem.startswith("notice") or stem == "copyright"):
            print(f"\n--- {file.name} ---")
            print(file.read_text(encoding="utf-8").rstrip())
    print()
