#!/bin/sh
# Download and install Diffdog for the current macOS user.

main() {
    set -eu

    base_url=https://diffdog.michaelwatts.me
    archive=Diffdog-arm64.zip
    app_dir="$HOME/Applications"
    destination="$app_dir/Diffdog.app"

    if [ "$(uname -s)" != Darwin ] || [ "$(uname -m)" != arm64 ]; then
        printf '%s\n' 'Diffdog requires an Apple Silicon Mac. If you are using a Rosetta terminal, retry from a native terminal.' >&2
        exit 1
    fi
    if [ -e "$destination" ] || [ -L "$destination" ]; then
        printf '%s\n' "Diffdog is already installed at $destination. Quit and move the existing copy out of that folder before reinstalling." >&2
        exit 1
    fi

    work=$(mktemp -d "${TMPDIR:-/tmp}/diffdog-install.XXXXXX")
    stage=
    trap 'if [ -n "$stage" ]; then rm -rf "$stage"; fi; rm -rf "$work"' EXIT
    trap 'exit 1' HUP INT TERM

    printf '%s\n' 'Downloading Diffdog…'
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 --max-time 180 \
        "$base_url/$archive" -o "$work/$archive"
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 --max-time 30 \
        "$base_url/$archive.sha256" -o "$work/checksum"
    expected=$(awk 'NR == 1 && $2 == "Diffdog-arm64.zip" { print $1 }' "$work/checksum")
    actual=$(shasum -a 256 "$work/$archive" | awk '{ print $1 }')
    if [ "$expected" != "$actual" ] || [ "${#actual}" -ne 64 ]; then
        printf '%s\n' 'Diffdog checksum verification failed; nothing was installed.' >&2
        exit 1
    fi

    ditto -x -k "$work/$archive" "$work/extracted"
    app="$work/extracted/Diffdog.app"
    bundle_id=$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")
    if [ "$bundle_id" != com.mj-watts.diffdog ] || [ ! -x "$app/Contents/MacOS/diffdog" ]; then
        printf '%s\n' 'The downloaded ZIP does not contain the expected Diffdog app.' >&2
        exit 1
    fi
    codesign --verify --deep --strict "$app"

    mkdir -p "$app_dir"
    stage=$(mktemp -d "$app_dir/.diffdog-install.XXXXXX")
    ditto "$app" "$stage/Diffdog.app"
    mv -n "$stage/Diffdog.app" "$app_dir/"
    if [ -e "$stage/Diffdog.app" ]; then
        printf '%s\n' "Could not install without overwriting $destination." >&2
        exit 1
    fi
    printf '\nInstalled at %s\nOpen it with: open "$HOME/Applications/Diffdog.app"\n' "$destination"
}

main "$@"
