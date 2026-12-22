#!/bin/sh
# Run from a checkout with the pinned toolchain available.
set -eu
cd "$(dirname "$0")/.."
test "$(uname -sm)" = "Linux x86_64"
case "$#:$*" in
    0:) deb=no ;;
    1:--deb) deb=yes ;;
    *) echo "Uso: $0 [--deb]" >&2; exit 2 ;;
esac
if [ "$deb" = yes ] && ! command -v dpkg-deb >/dev/null; then
    echo "Para gerar o arquivo .deb, instale dpkg-deb." >&2
    exit 1
fi
lock_sum=$(sha256sum < Cargo.lock)
manifest_sum=$(sha256sum < Cargo.toml)
notices=licenses/third-party/RUST-DEPENDENCIES.txt
expected=$(printf 'Cargo.lock SHA-256: %s\nCargo.toml SHA-256: %s' "${lock_sum%% *}" "${manifest_sum%% *}")
if [ "$(head -n 2 "$notices")" != "$expected" ]; then
    echo "Atualize os avisos de dependências conforme THIRD_PARTY_NOTICES.md." >&2
    exit 1
fi
mkdir -p target
stage=$(mktemp -d "$PWD/target/pacote-clodagy.XXXXXXXX")
trap 'rm -r -- "$stage"' EXIT
trap 'exit 1' HUP INT TERM
export TMPDIR="$stage"
memory_version=3.7.8
if [ ! -s "licenses/third-party/ai-memory-$memory_version/RUST-DEPENDENCIES.txt" ]; then
    echo "Atualize os avisos do ai-memory $memory_version conforme THIRD_PARTY_NOTICES.md." >&2
    exit 1
fi
memory_sha256=e15a74390bef0dacad5c80715d3d32dcdbd2c63eb864e1adb34dc148b67147c5
memory_asset=ai-memory-linux-x86_64.tar.gz
memory_archive=${CLODAGY_AI_MEMORY_ARCHIVE:-"$stage/$memory_asset"}
if [ -z "${CLODAGY_AI_MEMORY_ARCHIVE:-}" ]; then
    curl -fsSL --retry 2 --max-time 120 -o "$memory_archive" \
        "https://github.com/akitaonrails/ai-memory/releases/download/v$memory_version/$memory_asset"
fi
sum=$(sha256sum < "$memory_archive")
if [ "${sum%% *}" != "$memory_sha256" ]; then
    echo "Checksum inválido para o pacote oficial do ai-memory $memory_version." >&2
    exit 1
fi
tar -xzf "$memory_archive" -C "$stage" ./ai-memory ./LICENSE
if [ -n "${CLODAGY_SYSROOT:-}" ]; then
    ./scripts/build-linux-compat.sh "$CLODAGY_SYSROOT"
else
    cargo build --locked --release
fi
package_id=$(cargo pkgid --locked -p clodagy)
version=${package_id##*\#}
version=${version##*@}
name=clodagy-$version-linux-x86_64
mkdir -p "$stage/$name/docs" "$stage/$name/assets/agentes" dist
install -m 0755 "${CARGO_TARGET_DIR:-target}/release/clodagy" "$stage/$name/clodagy"
install -Dm0755 "$stage/ai-memory" "$stage/$name/lib/clodagy/ai-memory"
install -Dm0644 "$stage/LICENSE" "$stage/$name/lib/clodagy/ai-memory.LICENSE"
install -m 0644 docs/INSTALACAO.md "$stage/$name/README.md"
install -m 0644 LICENSE.md LICENSE-MIT LICENSE-APACHE THIRD_PARTY_NOTICES.md "$stage/$name/"
cp -R licenses "$stage/$name/"
install -m 0644 assets/clodagy.desktop assets/clodagy.png "$stage/$name/assets/"
install -m 0644 assets/agentes/README.md "$stage/$name/assets/agentes/"
install -m 0644 "docs/VALIDACAO-$version.md" "$stage/$name/docs/"
if [ "$deb" = yes ]; then
    deb_name=clodagy_${version}_amd64.deb
    ./scripts/package-deb.sh "$stage/$name" "$stage/$deb_name"
fi
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$stage" -czf "$stage/$name.tar.gz" "$name"
mv -- "$stage/$name.tar.gz" "dist/$name.tar.gz"
if [ "$deb" = yes ]; then
    mv -- "$stage/$deb_name" "dist/$deb_name"
fi
(
    cd dist
    sha256sum clodagy-*-linux-x86_64.tar.gz
    for package in clodagy_*_amd64.deb; do
        if [ -f "$package" ]; then sha256sum "$package"; fi
    done
) > "$stage/SHA256SUMS"
mv -- "$stage/SHA256SUMS" dist/SHA256SUMS
