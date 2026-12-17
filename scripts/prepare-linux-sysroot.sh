#!/bin/sh
# Download-only. Uses an isolated APT configuration and verifies the signed
# Ubuntu archive indexes. No package scripts or system installation.
set -eu
test "$(uname -sm)" = "Linux x86_64"
out=$(realpath -m "${1:?Indique uma pasta nova para a compilação compatível.}")
key=/usr/share/keyrings/ubuntu-archive-keyring.gpg
test -r "$key"
mkdir -m 700 "$out"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
cd "$tmp"
mkdir -p lists/partial cache/archives/partial conf.d
touch status
echo "deb [arch=amd64 signed-by=$key] https://archive.ubuntu.com/ubuntu jammy main" > jammy.list
cat > isolated.conf <<EOF
Dir::Etc::Parts "$tmp/conf.d";
Dir::Etc::main "/dev/null";
Dir::Etc::sourcelist "$tmp/jammy.list";
Dir::Etc::sourceparts "-";
Dir::State "$tmp";
Dir::State::status "$tmp/status";
Dir::Cache "$tmp/cache";
Acquire::Languages "none";
EOF
export APT_CONFIG="$tmp/isolated.conf"
apt-get -o APT::Update::Error-Mode=any update
apt-get download libc6:amd64 libc6-dev:amd64 libgcc-s1:amd64
for package in ./*.deb; do dpkg-deb -x "$package" "$out"; done
ln -sfn ../lib/x86_64-linux-gnu/ld-linux-x86-64.so.2 "$out/lib64/ld-linux-x86-64.so.2"
