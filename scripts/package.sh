#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 ]]; then
    echo "Usage: $0 <target> <cargo executable> <output directory>" >&2
    exit 2
fi

target=$1
binary=$2
output=$3
root="$(cd "$(dirname "$0")/.." && pwd)"
python=python3
if [[ "$target" == *-windows-* ]] && command -v python >/dev/null; then
    python=python
fi
version="$("$python" -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["package"]["version"])' "$root/Cargo.toml")"
mkdir -p "$output"
output="$(cd "$output" && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

case "$target" in
    aarch64-apple-darwin|x86_64-apple-darwin)
        arch=${target%%-*}
        platform="macos-$arch"
        package="kimaier-$version-$platform.zip"
        payload="kimaier-update-$platform.zip"
        bundle="$stage/Kimaier.app"
        mkdir -p "$bundle/Contents/"{MacOS,Resources}
        install -m 755 "$binary" "$bundle/Contents/MacOS/kimaier"
        cp "$root/icons/icon.icns" "$bundle/Contents/Resources/Kimaier.icns"
        touch "$bundle/Contents/Resources/kimaier-portable"
        "$python" - "$version" "$bundle/Contents/Info.plist" <<'PY'
import plistlib
import re
import sys

version, destination = sys.argv[1:]
with open(destination, 'wb') as file:
    plistlib.dump({
        'CFBundleName': 'Kimaier',
        'CFBundleDisplayName': 'Kimaier',
        'CFBundleIdentifier': 'kimaier',
        'CFBundleExecutable': 'kimaier',
        'CFBundleIconFile': 'Kimaier',
        'CFBundlePackageType': 'APPL',
        'CFBundleShortVersionString': re.match(r'\d+\.\d+\.\d+', version)[0],
        'CFBundleVersion': re.match(r'\d+\.\d+\.\d+', version)[0],
        'NSHighResolutionCapable': True,
    }, file)
PY
        if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
            codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$bundle"
        else
            codesign --force --sign - "$bundle"
        fi
        codesign --verify --strict "$bundle"
        if [[ -n "${APPLE_NOTARY_KEY_PATH:-}" ]]; then
            ditto -c -k --keepParent "$bundle" "$stage/notary.zip"
            xcrun notarytool submit "$stage/notary.zip" --wait                 --key "$APPLE_NOTARY_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER"
            xcrun stapler staple "$bundle"
        fi
        ditto -c -k --keepParent "$bundle" "$output/$payload"
        cp "$output/$payload" "$output/$package"
        ;;
    x86_64-unknown-linux-gnu)
        platform=linux-x86_64
        package="kimaier-$version-$platform.tar.gz"
        payload="kimaier-update-$platform"
        mkdir "$stage/Kimaier"
        install -m 755 "$binary" "$stage/Kimaier/kimaier"
        touch "$stage/Kimaier/kimaier-portable"
        install -m 755 "$binary" "$output/$payload"
        tar -czf "$output/$package" -C "$stage" Kimaier
        ;;
    x86_64-pc-windows-msvc)
        platform=windows-x86_64
        package="kimaier-$version-$platform.zip"
        payload="kimaier-update-$platform.exe"
        mkdir "$stage/Kimaier"
        cp "$binary" "$stage/Kimaier/kimaier.exe"
        touch "$stage/Kimaier/kimaier-portable"
        cp "$binary" "$output/$payload"
        "$python" - "$stage" "$output/$package" <<'PY'
import shutil
import sys

stage, destination = sys.argv[1:]
shutil.make_archive(destination.removesuffix('.zip'), 'zip', stage, 'Kimaier')
PY
        ;;
    *)
        echo "Unsupported release target: $target" >&2
        exit 2
        ;;
esac
printf '%s\n' "$output/$package" "$output/$payload"
