#!/usr/bin/env bash
# Run from apps/desktop with the output directory and architecture.
# NSH builds the full bundle. Notarize and staple before hashing the update.
# With no Apple env vars set the app is ad-hoc signed (enough for local
# testing). Set these to get a notarized Developer ID build:
#   APPLE_CERTIFICATE           base64-encoded .p12 developer ID certificate
#   APPLE_CERTIFICATE_PASSWORD  password for the .p12
#   APPLE_API_KEY               base64-encoded .p8 App Store Connect key
#   APPLE_API_KEY_ID            App Store Connect key id
#   APPLE_API_ISSUER            App Store Connect issuer UUID
set -euo pipefail

OUTDIR="$1"
ARCH="$2"
APP="$OUTDIR/Syncplay.app"
mkdir -p "$OUTDIR"
IDENTITY=""
if [ -n "${APPLE_CERTIFICATE:-}" ]; then
	WORK="$(mktemp -d)"
	KEYCHAIN="$WORK/build.keychain-db"
	KEYCHAIN_PASSWORD="$(openssl rand -hex 16)"
	security create-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
	security set-keychain-settings -lut 3600 "$KEYCHAIN"
	security unlock-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
	echo "$APPLE_CERTIFICATE" | base64 --decode >"$WORK/cert.p12"
	security import "$WORK/cert.p12" -k "$KEYCHAIN" -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign
	security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
	# shellcheck disable=SC2046
	security list-keychains -d user -s "$KEYCHAIN" $(security list-keychains -d user | sed -e 's/ *//' -e 's/"//g')
	IDENTITY="$(security find-identity -v -p codesigning "$KEYCHAIN" | grep -o '"[^"]*"' | head -1 | tr -d '"')"
	echo "Signing identity: $IDENTITY"
else
	IDENTITY="-"
fi

nsh package --target macos --arch "$ARCH" --icon assets/syncplay.svg --sign "$IDENTITY" --out "$OUTDIR"
# External launchers use the lowercase executable even on case-sensitive disks.
mv "$APP/Contents/MacOS/Syncplay" "$APP/Contents/MacOS/.runner"
mv "$APP/Contents/MacOS/.runner" "$APP/Contents/MacOS/syncplay"
/usr/libexec/PlistBuddy -c 'Set :CFBundleExecutable syncplay' "$APP/Contents/Info.plist"
if [ "$IDENTITY" = "-" ]; then
	codesign --force --sign - "$APP"
else
	codesign --force --options runtime --timestamp --sign "$IDENTITY" "$APP"
fi
codesign --verify --deep --strict --verbose=2 "$APP"

if [ "$IDENTITY" != "-" ] && [ -n "${APPLE_API_KEY:-}" ]; then
	echo "$APPLE_API_KEY" | base64 --decode >"$WORK/notary.p8"
	ditto -c -k --keepParent "$APP" "$WORK/Syncplay.zip"
	SUBMIT_LOG="$WORK/notary-submit.log"
	if ! xcrun notarytool submit "$WORK/Syncplay.zip" \
		--key "$WORK/notary.p8" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER" \
		--wait | tee "$SUBMIT_LOG"; then
		SUBMISSION_ID="$(grep -m1 'id:' "$SUBMIT_LOG" | awk '{print $2}')"
		[ -n "$SUBMISSION_ID" ] && xcrun notarytool log "$SUBMISSION_ID" \
			--key "$WORK/notary.p8" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER" || true
		exit 1
	fi
	xcrun stapler staple "$APP"
fi

archives=("$OUTDIR"/*-macos-*.tar.gz)
test "${#archives[@]}" -eq 1 && test -f "${archives[0]}" || exit 1
COPYFILE_DISABLE=1 tar -czf "${archives[0]}" -C "$OUTDIR" Syncplay.app
DMG="$OUTDIR/Syncplay-$ARCH.dmg"
hdiutil create -volname Syncplay -srcfolder "$APP" -ov -format UDZO "$DMG"
if [ "$IDENTITY" != "-" ]; then
	codesign --force --sign "$IDENTITY" "$DMG"
fi
echo "Created $DMG"
