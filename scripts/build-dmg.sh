#!/bin/zsh
# Puts a built Iris.app in the disk image people download: a window with Iris, the Applications
# folder and a thank-you note behind them (assets/dmg). Opens nothing on screen.
#   scripts/build-dmg.sh <Iris.app> <out.dmg>
#   scripts/build-dmg.sh --picture              draws assets/dmg/window.html again as the
#                                               window's picture, with Playwright's Chromium
#
# The image is signed only with an Apple "Developer ID Application" $SIGN_IDENTITY. Never sign it
# with our own certificate: macOS 27.3 then refuses to open the image at all ("Iris.dmg" Not
# Opened), while the same image unsigned opens straight away. The app inside keeps its signature.
set -euo pipefail
APP="${1:-}" OUT="${2:-}"
[[ "$APP" == "--picture" ]] || APP="${APP:A}" OUT="${OUT:A}"   # before cd: they may be relative
cd "$(dirname "$0")/.."
source scripts/lib.sh
iris_use_standard_path
ART="$PWD/assets/dmg"

fail() { print -u2 "build-dmg: $1"; exit 1; }
command -v uv >/dev/null || fail "uv is missing (brew install uv)."

if [[ "$APP" == "--picture" ]]; then
  shells=("$HOME"/Library/Caches/ms-playwright/chromium_headless_shell-*/*/chrome-headless-shell(Nn))
  (( $#shells )) || fail "Playwright's Chromium is missing (npx playwright install chromium-headless-shell)."
  WORK=$(mktemp -d)
  trap 'rm -rf "$WORK"' EXIT
  for scale in 1 2; do
    "$shells[-1]" --hide-scrollbars --allow-file-access-from-files --force-device-scale-factor=$scale \
      --window-size=660,495 --virtual-time-budget=3000 --screenshot="$WORK/$scale.png" \
      "file://$ART/window.html" >/dev/null 2>&1
    [[ "$(sips -g pixelWidth "$WORK/$scale.png" | awk '/pixelWidth/{print $2}')" == $((660 * scale)) ]] \
      || fail "the picture came out the wrong size at ${scale}x."
  done
  # Both sizes in one file, as Finder wants them. JPEG inside: a third of the size, and it looks the same.
  uv run --quiet --no-project --with pillow==13.0.0 python3 - "$WORK" "$ART/background.tiff" <<'PY'
import sys
from PIL import Image
work, out = sys.argv[1:]
one, two = (Image.open(f"{work}/{scale}.png").convert("RGB") for scale in (1, 2))
two.encoderinfo = {"dpi": (144, 144), "compression": "jpeg", "quality": 85}
one.save(out, save_all=True, append_images=[two], dpi=(72, 72), compression="jpeg", quality=85)
PY
  echo "✓ $ART/background.tiff"
  exit 0
fi

[[ $# == 2 && "$APP" == *.app && -d "$APP" ]] || fail "give the app and the disk image to write: build-dmg.sh Iris.app Iris.dmg"
mkdir -p "${OUT:h}"
# Made in a folder of its own beside $OUT, and moved there only once it's finished and checked.
WORK=$(mktemp -d "${OUT:h}/.build-dmg.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
# The disk's own icon is never drawn large, so it leaves out the app icon's big sizes (2 MB).
iconutil -c iconset assets/AppIcon.icns -o "$WORK/disk.iconset"
rm -f "$WORK"/disk.iconset/icon_{256x256,512x512}*.png
iconutil -c icns "$WORK/disk.iconset" -o "$WORK/disk.icns"
uv run --quiet --no-project --with dmgbuild==2.0.0 --with ds_store==1.3.4 --with mac_alias==2.2.4 dmgbuild \
  -s scripts/dmg-settings.py -D app="$APP" -D icon="$WORK/disk.icns" -D background="$ART/background.tiff" \
  Iris "$WORK/Iris.dmg" >/dev/null
if [[ "${SIGN_IDENTITY:-}" == "Developer ID Application:"* ]]; then
  codesign --timestamp --sign "$SIGN_IDENTITY" "$WORK/Iris.dmg"
fi
hdiutil verify -quiet "$WORK/Iris.dmg" || fail "the disk image doesn't verify."
mv -f "$WORK/Iris.dmg" "$OUT"
echo "✓ $OUT ($(du -h "$OUT" | awk '{print $1}'))"
