#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/.."
root="$PWD"
version=0.72.0
release="https://github.com/Wilfred/difftastic/releases/download/$version"
archive="difft-$version-aarch64-apple-darwin.tar.gz"
archive_sha=959ce3e4b661663a6bb0b79de5e03051897e521e99c1b85f3c810b54f025ec93
license_sha=76f1045e65caa521762a76bbddcc24b6e6ec2251a097d0b3975ca35de47f11e2
bundle="$root/dist/Diffdog.app"
zip="$root/dist/Diffdog-arm64.zip"
cache="$root/target/difftastic/$version"

if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo 'Run the packaging script on an Apple Silicon Mac.' >&2
  exit 1
fi

verify() {
  printf '%s  %s\n' "$1" "$2" | shasum -a 256 -c - >/dev/null
}

fetch() {
  local url="$1" hash="$2" output="$3"
  if [[ -f "$output" ]] && verify "$hash" "$output"; then
    return
  fi
  # A cached GitHub release redirect can point to an expired signed URL.
  curl --fail --silent --show-error --location --max-time 180 "$url" -o "$output.tmp" ||
    curl --fail --silent --show-error --location --retry 2 --max-time 180 \
      "$url?diffdog-download=$(date +%s)" -o "$output.tmp"
  verify "$hash" "$output.tmp"
  mv "$output.tmp" "$output"
}

mkdir -p "$cache"
fetch "$release/$archive" "$archive_sha" "$cache/$archive"
fetch "https://raw.githubusercontent.com/Wilfred/difftastic/$version/LICENSE" "$license_sha" "$cache/LICENSE"
tar -xzf "$cache/$archive" -C "$cache" difft

export MACOSX_DEPLOYMENT_TARGET=11.0
cargo build --locked --release --target aarch64-apple-darwin --target-dir "$root/target"

rm -rf "$bundle"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp macos/Info.plist "$bundle/Contents/Info.plist"
install -m 644 macos/Diffdog.icns "$bundle/Contents/Resources/Diffdog.icns"
install -m 755 "$root/target/aarch64-apple-darwin/release/diffdog" "$bundle/Contents/MacOS/diffdog"
install -m 755 "$cache/difft" "$bundle/Contents/Resources/difft"
install -m 644 "$cache/LICENSE" "$bundle/Contents/Resources/Difftastic-LICENSE.txt"
install -m 644 LICENSE "$bundle/Contents/Resources/Diffdog-LICENSE.txt"
plutil -lint "$bundle/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$bundle/Contents/Resources/difft"
codesign --force --sign - --timestamp=none "$bundle"
codesign --verify --deep --strict "$bundle"
rm -f "$zip"
ditto -c -k --keepParent "$bundle" "$zip"
(
  cd "$root/dist"
  shasum -a 256 "${zip##*/}" > "${zip##*/}.sha256"
)
install -m 755 scripts/install.sh "$root/dist/install.sh"
printf '\nApp: %s\nZIP: %s\nInstaller: %s\nChecksum: %s\n' "$bundle" "$zip" "$root/dist/install.sh" "$zip.sha256"
