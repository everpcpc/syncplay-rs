#!/usr/bin/env bash
# Run from the repository root on the target architecture.
set -euo pipefail

mkdir -p "$1"
out=$(realpath "$1")
cd apps/desktop
version=$(jq -er .version nsh.json)
arch=$(uname -m)
case "$arch" in
  x86_64) deb_arch=amd64 ;;
  aarch64) deb_arch=arm64 ;;
  *) echo "Unsupported Linux architecture: $arch" >&2; exit 1 ;;
esac

# NSH also writes the versioned portable archive used by the updater.
for format in deb rpm; do
  nsh package --target linux --name syncplay --icon assets/syncplay.svg \
    --format "$format" --out "$out"
done

deb="$out/syncplay_${version}_${deb_arch}.deb"
rpm="$out/syncplay-${version}-1.${arch}.rpm"
test "$(dpkg-deb -f "$deb" Architecture)" = "$deb_arch"
test "$(dpkg-deb -f "$deb" Version)" = "$version"
file "$rpm" | grep -F 'RPM'
tar -tzf "$out/syncplay-$version-linux-$arch.tar.gz" syncplay/syncplay syncplay/nsh/app.json
