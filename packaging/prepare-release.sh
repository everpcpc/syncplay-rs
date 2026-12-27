#!/usr/bin/env bash
# Run from the repository root after downloading all five build artifacts.
set -euo pipefail
: "${NSH_UPDATE_KEY:?Missing NSH_UPDATE_KEY repository secret}"
: "${VERSION:?Missing release version}"
dist=$(cd "$1" && pwd)
base_url="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY/releases/download/v$VERSION"

for installer in Syncplay-{arm64,x86_64}.dmg Syncplay-setup.exe \
  syncplay_"$VERSION"_{amd64,arm64}.deb syncplay-"$VERSION"-1.{x86_64,aarch64}.rpm; do
  if [[ ! -s "$dist/$installer" ]]; then
    echo "Missing installer: $installer" >&2
    exit 1
  fi
done

key=$(mktemp)
trap 'rm -f "$key"' EXIT
printf '%s' "$NSH_UPDATE_KEY" > "$key"
unset NSH_UPDATE_KEY
nsh update-manifest --entry apps/desktop --out "$dist" --key "$key" \
  --base-url "$base_url" \
  "$dist"/syncplay-"$VERSION"-linux-{x86_64,aarch64}.tar.gz \
  "$dist"/Syncplay-"$VERSION"-macos-{x86_64,aarch64}.tar.gz \
  "$dist/Syncplay-$VERSION-windows-x86_64.zip"
rm -f "$key"

cd "$dist"
test -s latest.json.sig
jq -e --arg v "$VERSION" '
  .id == "com.everpcpc.syncplay" and .version == $v and
  (.platforms | keys) == ["linux-aarch64","linux-x86_64","macos-aarch64","macos-x86_64","windows-x86_64"]
' latest.json

# Keep /releases/latest/download links stable without signing moving URLs.
cp "syncplay-$VERSION-linux-x86_64.tar.gz" Syncplay-linux-x64.tar.gz
cp "syncplay-$VERSION-linux-aarch64.tar.gz" Syncplay-linux-arm64.tar.gz
cp "Syncplay-$VERSION-windows-x86_64.zip" Syncplay-windows-x64.zip
rm -f SHA256SUMS
sha256sum -- * > SHA256SUMS
