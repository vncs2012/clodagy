#!/bin/sh
# Link only the application against the older C runtime. Build tools and
# procedural macros continue to run against the build host's own libc.
set -eu
test "$(uname -sm)" = "Linux x86_64"
root=$(realpath "${1:?Indique a pasta das bibliotecas do Ubuntu 22.04.}")
cd "$(dirname "$0")/.."
lib="$root/lib/x86_64-linux-gnu"
dev="$root/usr/lib/x86_64-linux-gnu"
loader="$lib/ld-linux-x86-64.so.2"
test -f "$lib/libgcc_s.so.1" && test -f "$dev/libc.so" && test -f "$dev/Scrt1.o" || {
    echo "Faltam libc6, libc6-dev ou libgcc-s1 no diretório indicado." >&2
    exit 1
}
test "$(realpath "$root/lib64/ld-linux-x86-64.so.2")" = "$loader" || {
    echo "O carregador de lib64 deve apontar para a cópia dentro do diretório indicado." >&2
    exit 1
}
cargo rustc --locked --release --bin clodagy -- \
    -C "link-arg=--sysroot=$root" -C "link-arg=-B$dev/" \
    -C "link-arg=-L$lib" -C "link-arg=-L$dev"
binary="${CARGO_TARGET_DIR:-target}/release/clodagy"
version=$(LC_ALL=C readelf --version-info "$binary" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)
if ! dpkg --compare-versions "${version#GLIBC_}" le 2.35 || readelf -d "$binary" | grep -Eq 'RPATH|RUNPATH'; then
    echo "Vínculo incompatível com glibc 2.35 ($version)." >&2
    exit 1
fi
"$loader" --library-path "$lib:$dev" "$binary" --help
echo "Versão máxima de símbolo da glibc exigida pelo aplicativo: $version"
