#!/usr/bin/env bash
# Build the ordinary Android wallpaper picker and its live wallpaper service.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
src="$root/desktop/wallpaper-app"
sdk="${ANDROID_SDK_ROOT:-${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK}}"
bt="$sdk/build-tools/${WALLPAPER_BUILD_TOOLS:-36.0.0}"
api="$sdk/platforms/android-36/android.jar"
keydir="${WALLPAPER_SIGNING_DIR:-${XDG_CONFIG_HOME:-$HOME/.config}/stepx-companion/wallpaper-signing}"
outdir="$root/desktop/.runtime"
mkdir -p "$outdir"
out="$(mktemp -d "$outdir/wallpaper-build.XXXXXXXX")"
trap 'rm -rf -- "$out"' EXIT
mkdir -p "$out/classes" "$out/gen" "$out/dex"
"$bt/aapt2" compile --dir "$src/res" -o "$out/resources.zip"
"$bt/aapt2" link -I "$api" --manifest "$src/AndroidManifest.xml" --java "$out/gen" -o "$out/app.apk" "$out/resources.zip"
javac -encoding UTF-8 -source 8 -target 8 -Xlint:-options \
  -bootclasspath "$(dirname "$api")/core-for-system-modules.jar:$api" -d "$out/classes" \
  "$src"/src/com/stepx/wallpapers/*.java "$out/gen/com/stepx/wallpapers/R.java"
jar cf "$out/classes.jar" -C "$out/classes" .
"$bt/d8" --release --min-api 33 --lib "$api" --output "$out/dex" "$out/classes.jar"
(cd "$out/dex" && zip -q "$out/app.apk" classes.dex)
"$bt/zipalign" -f 4 "$out/app.apk" "$out/aligned.apk"
# Keep this app's signer stable across builds so an update preserves the user's wallpaper.
if [[ ! -d "$keydir" ]]; then
  mkdir -p "$(dirname "$keydir")"
  (umask 077
   first="$(mktemp -d "$(dirname "$keydir")/.wallpaper-key.XXXXXXXX")"
   trap 'rm -rf -- "$first"' EXIT
   python3 -c 'import secrets; print(secrets.token_urlsafe(40))' > "$first/pass"
   keytool -genkeypair -keystore "$first/signer.p12" -storetype PKCS12 -storepass:file "$first/pass" \
     -keypass:file "$first/pass" -alias wallpaper -keyalg RSA -keysize 3072 -validity 10000 \
     -dname 'CN=StepX Wallpapers' >/dev/null
   python3 - "$first" "$keydir" <<'PY'
import os, sys
try:
    os.rename(sys.argv[1], sys.argv[2])
except OSError:
    if not os.path.isfile(os.path.join(sys.argv[2], 'signer.p12')):
        raise
PY
  )
fi
"$bt/apksigner" sign --v4-signing-enabled false --ks "$keydir/signer.p12" --ks-key-alias wallpaper \
  --ks-pass "file:$keydir/pass" --out "$out/signed.apk" "$out/aligned.apk"
"$bt/apksigner" verify "$out/signed.apk"
mv -f "$out/signed.apk" "$root/desktop/assets/stepx-wallpapers.apk"
