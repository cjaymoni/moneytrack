#!/usr/bin/env bash
# Writes both apps' icons from the logo: Android's adaptive icon layers as vector drawables,
# and the iPhone's 1024 px icon, light and dark, into the app's asset catalog.
#
# Needs only macOS: Quick Look renders the SVG, and sips takes out the alpha channel, which
# App Store Connect refuses in an app icon even when every pixel is opaque.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
design="$root/design/brand"
icons="$root/ios/Moneytrack/Assets.xcassets/AppIcon.appiconset"

python3 "$root/tools/brand/logo.py" --app-icons "$design" "$root/android/app/src/main/res"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

render() {
    local svg="$1" png="$2"
    qlmanage -t -s 1024 -o "$work" "$svg" >/dev/null
    local rendered="$work/$(basename "$svg").png"
    [ -f "$rendered" ] || { echo "Quick Look did not render $svg" >&2; exit 1; }
    # Through JPEG at full quality and back: the only way sips has to drop the alpha channel.
    sips -s format jpeg -s formatOptions 100 "$rendered" --out "$work/flat.jpg" >/dev/null
    sips -s format png "$work/flat.jpg" --out "$png" >/dev/null
    echo "$png"
}

mkdir -p "$icons"
render "$design/moneytrack-app-icon.svg" "$icons/AppIcon.png"
render "$design/moneytrack-app-icon-dark.svg" "$icons/AppIcon-dark.png"
