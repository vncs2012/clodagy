#!/bin/sh
# Recebe a árvore do pacote Linux preparada por package-linux.sh.
set -eu
umask 022
export LC_ALL=C

if [ "$#" -ne 2 ]; then
    echo "Uso: $0 DIRETORIO_DO_PACOTE DESTINO.deb" >&2
    exit 2
fi
stage=$(realpath -- "$1")
case $2 in
    /*.deb) out=$2 ;;
    *.deb) out=$PWD/$2 ;;
    *) echo "Indique um destino com extensão .deb." >&2; exit 2 ;;
esac
binary=$stage/clodagy
memory=$stage/lib/clodagy/ai-memory
if ! readelf -h "$binary" | grep -q 'Machine:.*Advanced Micro Devices X86-64'; then
    echo "O executável do pacote deve ser Linux amd64." >&2
    exit 1
fi
symbols=$(readelf --version-info "$binary" "$memory")
glibc=$(printf '%s\n' "$symbols" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sort -Vu | tail -n 1)
if [ -z "$glibc" ]; then
    echo "Não foi possível identificar a versão da glibc requerida pelo executável." >&2
    exit 1
fi
help=$("$binary" --help)
version=$(printf '%s\n' "$help" | sed -n '1s/^Clodagy //p')
dpkg --validate-version "$version"

tmp=$(mktemp -d -- "$(dirname -- "$out")/.clodagy-deb.XXXXXXXX")
trap 'rm -r -- "$tmp"' EXIT
trap 'exit 1' HUP INT TERM
root=$tmp/root
doc=$root/usr/share/doc/clodagy
install -Dm0755 -- "$binary" "$root/usr/bin/clodagy"
install -Dm0755 -- "$memory" "$root/usr/lib/clodagy/ai-memory"
install -Dm0644 -- "$stage/lib/clodagy/ai-memory.LICENSE" "$doc/ai-memory.LICENSE"
install -Dm0644 -- "$stage/assets/clodagy.desktop" "$root/usr/share/applications/clodagy.desktop"
install -Dm0644 -- "$stage/assets/clodagy.png" "$root/usr/share/pixmaps/clodagy.png"
install -Dm0644 -- "$stage/README.md" "$doc/README.md"
install -m 0644 -- "$stage/LICENSE.md" "$stage/LICENSE-MIT" "$stage/LICENSE-APACHE" \
    "$stage/THIRD_PARTY_NOTICES.md" "$doc/"
cp -R -- "$stage/licenses" "$doc/licenses"
# O Ubuntu Base pode descartar os demais arquivos em /usr/share/doc.
# Mantenha os termos completos também no arquivo que o dpkg preserva.
(
    cd "$doc"
    printf '%s\n' LICENSE.md LICENSE-MIT LICENSE-APACHE THIRD_PARTY_NOTICES.md \
        ai-memory.LICENSE > "$tmp/notices"
    find licenses -type f -print > "$tmp/licenses"
    sort "$tmp/licenses" >> "$tmp/notices"
    while IFS= read -r notice; do
        printf '=== %s ===\n\n' "$notice"
        cat -- "$notice"
        printf '\n\n'
    done < "$tmp/notices" > copyright
)
install -Dm0644 -- "$stage/assets/agentes/README.md" "$doc/assets/agentes/README.md"
cp -R -- "$stage/docs" "$doc/docs"
find "$doc/docs" -type d -exec chmod 0755 {} +
find "$doc/docs" -type f -exec chmod 0644 {} +

mkdir -m 0755 "$root/DEBIAN"
installed_size=$(find "$root/usr" -type f -printf '%s\n' | awk '{ total += int(($1 + 1023) / 1024) } END { print total }')
# O domínio reservado identifica o pacote sem atribuir um contato pessoal.
cat > "$root/DEBIAN/control" <<EOF
Package: clodagy
Version: $version
Architecture: amd64
Section: devel
Priority: optional
Maintainer: Clodagy <clodagy@clodagy.invalid>
Installed-Size: $installed_size
Depends: libc6 (>= ${glibc#GLIBC_}), libgcc-s1, libegl1, libgl1, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libxrender1, zlib1g
Recommends: git, wl-clipboard
Suggests: tmux, curl, ca-certificates
Description: Área de trabalho para agentes de terminal
 Interface gráfica para organizar projetos e tarefas e acompanhar
 conversas e terminais de agentes locais.
EOF

export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-0}
find "$root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
dpkg-deb --root-owner-group -Zxz -z4 --build "$root" "$tmp/clodagy.deb"
mv -fT -- "$tmp/clodagy.deb" "$out"
