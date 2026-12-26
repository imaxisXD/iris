#!/bin/zsh
# Builds a prebuilt Iris for other Macs: dist/Iris-<version>.dmg, which people download, and
# dist/Iris-<version>.zip, which Iris updates itself from. Both run without Xcode, the Metal
# Toolchain or a checkout. It doesn't publish anything; it prints the command that
# would. Signing is $SIGN_IDENTITY (ad hoc by default; a Developer ID with NOTARY_PROFILE notarizes).
#   scripts/release.sh          the changelog's newest issue (CHANGELOG-RULES.md)
#   scripts/release.sh 0.2.0    the same, checked: it must be the newest issue
#
# Like update.sh it builds a commit, never the files on disk: HEAD (or $IRIS_COMMIT), in a
# clean worktree of its own. Git-ignored eval work (IRIS_EVAL_PATHS in lib.sh) isn't in that
# worktree, so it can't end up in the app.
#
# Signing, in $SIGN_IDENTITY (default: ad hoc, "-"):
#   "-"                              ad hoc. Gatekeeper blocks the first open, and macOS asks
#                                    for Accessibility again after every update.
#   "Iris Local Signing"             the self-signed identity from make-signing-cert.sh, the
#                                    same on every release, so Accessibility should survive
#                                    updates. Gatekeeper still blocks the first open.
#   "Developer ID Application: …"    Apple-issued. With NOTARY_PROFILE set (a keychain profile
#                                    from `xcrun notarytool store-credentials`), the zip is
#                                    notarized and stapled, and opens without a warning.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/lib.sh
iris_use_standard_path
ROOT="$PWD"

fail() { print -u2 "release: $1"; exit 1; }

ALLOW_ADHOC=0
if [[ "${1:-}" == "--allow-adhoc" ]]; then
  ALLOW_ADHOC=1
  shift
fi

COMMIT=$(git rev-parse "${IRIS_COMMIT:-HEAD}")
# A release is the changelog's newest issue at that commit, and releasing it freezes it.
NEWEST=$(git show "$COMMIT:Sources/Iris/Resources/Changelog.md" | sed -nE 's/^# v?([0-9]+\.[0-9]+\.[0-9]+).*/\1/p' | head -n 1)
VERSION="${1:-$NEWEST}"
[[ "$VERSION" =~ '^[0-9]+\.[0-9]+\.[0-9]+$' ]] || fail "give a version like 0.2.0 (got '${VERSION}')."
[[ "$VERSION" == "$NEWEST" ]] || fail "the changelog's newest issue is $NEWEST, not $VERSION. Write the issue first (CHANGELOG-RULES.md)."
git rev-parse -q --verify "refs/tags/v$VERSION" >/dev/null && fail "v$VERSION is already released. Changes since then go in a new issue."
SHORT=$(git rev-parse --short "$COMMIT")
export SIGN_IDENTITY="${SIGN_IDENTITY:--}"
if [[ "$SIGN_IDENTITY" == "-" && "$ALLOW_ADHOC" != "1" ]]; then
  fail "refusing ad-hoc signing (SIGN_IDENTITY=-): an ad-hoc release cannot self-update later. Set SIGN_IDENTITY=\"Iris Local Signing\" or \"Developer ID Application: …\" (or pass --allow-adhoc for a throwaway local build)."
fi

command -v uv >/dev/null || fail "uv is missing (brew install uv); the disk image needs it."

TREE="$ROOT/.build/release-tree"
iris_worktree_at "$TREE" "$COMMIT"
# Tracked, untracked or ignored: --others without --exclude-standard lists them all.
[[ -z "$(git -C "$TREE" ls-files --cached --others -- "${IRIS_EVAL_PATHS[@]}")" ]] || fail "eval files are in the release tree."

echo "→ Iris $VERSION from $SHORT, signed: $SIGN_IDENTITY"
IRIS_RELEASE=1 IRIS_VERSION="$VERSION" "$TREE/scripts/build-app.sh"
APP="$TREE/build/Iris.app"

echo "→ Checking the app needs nothing from Xcode…"
# Every library it loads must come with macOS or sit inside the bundle.
outside=$(otool -L "$APP/Contents/MacOS/Iris" | tail -n +2 | awk '{print $1}' \
  | grep -vE '^(/System/Library/|/usr/lib/|@rpath/|@executable_path/|@loader_path/)' || true)
[[ -z "$outside" ]] || fail "the app links libraries outside macOS:
$outside"
rpath_libs=$(otool -L "$APP/Contents/MacOS/Iris" | awk '/@rpath\//{print $1}')
for lib in ${(f)rpath_libs}; do
  [[ -e "$APP/Contents/Frameworks/${lib#@rpath/}" ]] || fail "the app needs $lib, which isn't in the bundle."
done
metallib=$(find "$APP/Contents/Resources" -name default.metallib | head -n 1)
[[ -n "$metallib" ]] || fail "MLX's default.metallib isn't in the bundle."
otool -l "$APP/Contents/MacOS/Iris" | grep -q __llvm_prf_cnts \
  && fail "the app was built with code-coverage counters (see build-app.sh)."
codesign --verify --deep --strict "$APP" || fail "the signature doesn't verify."
# No developer paths baked into Info.plist (a release has no checkout to update from).
! /usr/libexec/PlistBuddy -c "Print :IrisSourcePath" "$APP/Contents/Info.plist" >/dev/null 2>&1 \
  || fail "Info.plist still points at a checkout."
# Verify the shipped binary's policy verifier rejects forged envelopes (and accepts valid ones when the key is present).
BAD_POLICY=$(mktemp -t iris-bad-policy)
print -r -- '{"payload":"e30=","sigs":[{"key":"policy-2026-a","sig":"AAAA"}]}' > "$BAD_POLICY"
if "$APP/Contents/MacOS/Iris" --verify-policy "$BAD_POLICY" >/dev/null 2>&1; then
  rm -f "$BAD_POLICY"
  fail "shipped binary accepted an invalid policy signature!"
fi
rm -f "$BAD_POLICY"
if [[ -f "$HOME/.config/iris/update-keys/iris-policy-primary.pem" ]] && command -v uv >/dev/null 2>&1; then
  uv run --with cryptography python3 "$ROOT/scripts/publish-update-feed.py" \
    --platform macos-arm64 --latest "$VERSION" --level soft \
    --skip-asset-check --iris-bin "$APP/Contents/MacOS/Iris" >/dev/null \
    || fail "shipped binary failed --verify-policy self-check!"
fi

# Made here and moved to dist/ at the very end, so a release that fails partway leaves nothing
# there that looks finished.
STAGE="$TREE/build/release"
rm -rf "$STAGE"
mkdir -p "$STAGE"
ZIP="$STAGE/Iris.zip"
DMG="$STAGE/Iris.dmg"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"

if [[ "$SIGN_IDENTITY" == "Developer ID Application:"* && -n "${NOTARY_PROFILE:-}" ]]; then
  echo "→ Notarizing (this waits for Apple, usually a few minutes)…"
  xcrun notarytool submit "$ZIP" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$APP"
  rm -f "$ZIP"
  ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"
fi

# Nothing in the app names the Mac or the person that built it.
if grep -a -q -e "$HOME" -e "$ROOT" "$APP/Contents/MacOS/Iris"; then
  fail "the app contains this Mac's paths ($HOME). build-app.sh should map them to /iris."
fi
echo "→ What Gatekeeper will say on another Mac:"
spctl --assess --type execute --verbose=2 "$APP" 2>&1 | sed 's/^/    /' || true

"$TREE/scripts/build-dmg.sh" "$APP" "$DMG"
if [[ "$SIGN_IDENTITY" == "Developer ID Application:"* && -n "${NOTARY_PROFILE:-}" ]]; then
  xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$DMG"
fi

# Each under two names: its version, and one that never changes, for links to the latest download
# (releases/latest/download/Iris.dmg and Iris.zip).
DIST="$ROOT/dist"
mkdir -p "$DIST"
for kind in dmg zip; do
  cp "$STAGE/Iris.$kind" "$DIST/Iris-$VERSION.$kind"
  mv -f "$STAGE/Iris.$kind" "$DIST/Iris.$kind"
  echo "✓ $DIST/Iris-$VERSION.$kind ($(du -h "$DIST/Iris.$kind" | awk '{print $1}')), and the same as $DIST/Iris.$kind"
  echo "  sha256 $(shasum -a 256 "$DIST/Iris.$kind" | awk '{print $1}')"
done
echo "  Nothing is published. To publish it as a GitHub release:"
echo "    git tag v$VERSION $SHORT && git push origin v$VERSION"
echo "    gh release create v$VERSION \"$DIST/Iris-$VERSION.zip\" \"$DIST/Iris.zip\" \"$DIST/Iris-$VERSION.dmg\" \"$DIST/Iris.dmg\" --draft --title \"Iris $VERSION\" --notes \"…\""
echo "  Then publish the signed update feed (after the Mac zip and both Windows installers, x64 and arm64, each signed with gpui/windows/sign-release.py, are live):"
echo "    uv run --with cryptography python3 scripts/publish-update-feed.py --platform all --latest $VERSION --level recommended --push"
if [[ -x scripts/offstage.sh ]]; then
  echo "  Once it's public, try what people download, on a Mac that has never had Iris:"
  echo "    scripts/offstage.sh check-download $VERSION"
fi
