#!/usr/bin/env bash
# Build and package the syncplay-server binary as a tarball.
# Usage: packaging/server/package.sh <out-dir> <arch-label> [cargo-build-args...]
set -euo pipefail

out_dir=${1:?output directory required}
arch=${2:?arch label required (e.g. x86_64, aarch64)}
shift 2

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"

version=$(jq -r .version crates/server/Cargo.toml 2>/dev/null || sed -n 's/^version = "\(.*\)"/\1/p' crates/server/Cargo.toml | head -1)

cargo build --release --locked -p syncplay-server "$@"

# Locate the built binary (respects --target if passed).
target_dir="target/release"
for ((i = 1; i <= $#; i++)); do
  if [[ "${!i}" == "--target" ]]; then
    next=$((i + 1))
    target_dir="target/${!next}/release"
  fi
done
bin="$target_dir/syncplay-server"
[[ -x "$bin" ]] || { echo "Missing built binary: $bin" >&2; exit 1; }

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
pkg="syncplay-server-$version-linux-$arch"
mkdir -p "$stage/$pkg"
cp "$bin" "$stage/$pkg/"
cp LICENSE crates/server/README.md "$stage/$pkg/"
mkdir -p "$out_dir"
tar -C "$stage" -czf "$out_dir/$pkg.tar.gz" "$pkg"
echo "Packaged $out_dir/$pkg.tar.gz"
