#!/usr/bin/env bash
# Build the S6F0M Workbench APK without Gradle, using aapt2 + javac + d8 + apksigner.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_SDK_ROOT:-/home/kairo/.build-tools/android-sdk}"
BT="$SDK/build-tools/34.0.0"
PLATFORM="$SDK/platforms/android-34/android.jar"
NDK="${ANDROID_NDK_HOME:-$SDK/ndk/28.2.13676358}"
JNI_OUT="${JNI_OUT:-/tmp/s6jni}"

cd "$ROOT"
# Build-tools 34's d8 (R8 8.2.2) crashes on JDK 24+. Prefer the JDK 17 used for this project.
JAVA_MAJOR="$(java -version 2>&1 | sed -n 's/.*version "\([0-9]*\).*/\1/p' | head -1)"
if [ -n "$JAVA_MAJOR" ] && [ "$JAVA_MAJOR" -ge 24 ]; then
  if [ -x /tmp/jdk17/bin/java ]; then
    export JAVA_HOME=/tmp/jdk17 PATH=/tmp/jdk17/bin:$PATH
    echo "note: switching to JDK 17 at /tmp/jdk17 (d8 does not support JDK $JAVA_MAJOR)"
  else
    echo "error: build-tools 34 d8 needs JDK 17 (found JDK $JAVA_MAJOR). Set JAVA_HOME to a JDK 17 install." >&2
    exit 1
  fi
fi
if [ ! -f android/assets/index.html ]; then
  echo "error: local android/assets/index.html not found (Android shell assets are local-only, not in git)." >&2
  exit 1
fi

WORK="build/android"
rm -rf "$WORK"
mkdir -p "$WORK/gen" "$WORK/classes" "$WORK/dex" "$WORK/jni"

# 1. Build the Rust JNI core for three Android ABIs if it is not already built.
if [ ! -f "$JNI_OUT/arm64-v8a/libs6f0m_android.so" ]; then
  ANDROID_NDK_HOME="$NDK" ~/.cargo/bin/cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -o "$JNI_OUT" build --release -p s6f0m-android
fi

# 2. Compile resources and link the manifest + assets.
"$BT/aapt2" compile --dir android/res -o "$WORK/res.zip"
"$BT/aapt2" link -o "$WORK/base.apk" \
  --manifest android/AndroidManifest.xml \
  -I "$PLATFORM" \
  -A android/assets \
  --java "$WORK/gen" \
  --min-sdk-version 24 --target-sdk-version 34 \
  "$WORK/res.zip"

# 3. Compile Java and dex it.
find android/src "$WORK/gen" -name '*.java' > "$WORK/sources.txt"
javac --release 8 -Xlint:-options -classpath "$PLATFORM" -d "$WORK/classes" @"$WORK/sources.txt"
"$BT/d8" --release --lib "$PLATFORM" --min-api 24 --output "$WORK/dex" $(find "$WORK/classes" -name '*.class')

# 4. Add classes.dex and native libraries (stored uncompressed) to the APK.
python3 - "$WORK" "$JNI_OUT" <<'PY'
import os, sys, zipfile
work, jni = sys.argv[1], sys.argv[2]
base = os.path.join(work, "base.apk")
out = os.path.join(work, "unaligned.apk")
with zipfile.ZipFile(base, "r") as zin, zipfile.ZipFile(out, "w") as zout:
    for item in zin.infolist():
        data = zin.read(item.filename)
        zi = zipfile.ZipInfo(item.filename, date_time=item.date_time)
        zi.compress_type = item.compress_type
        zi.external_attr = item.external_attr
        zout.writestr(zi, data)
    dex = os.path.join(work, "dex", "classes.dex")
    zout.write(dex, "classes.dex", compress_type=zipfile.ZIP_DEFLATED)
    for abi in ("arm64-v8a", "armeabi-v7a", "x86_64"):
        so = os.path.join(jni, abi, "libs6f0m_android.so")
        if os.path.exists(so):
            zi = zipfile.ZipInfo("lib/%s/libs6f0m_android.so" % abi)
            zi.compress_type = zipfile.ZIP_STORED
            zi.external_attr = 0o100755 << 16
            with open(so, "rb") as f:
                zout.writestr(zi, f.read())
PY

# 5. Align and sign.
"$BT/zipalign" -f -p 4 "$WORK/unaligned.apk" "$WORK/aligned.apk"
mkdir -p dist
KS="${HOME}/.android/debug.keystore"
if [ ! -f "$KS" ]; then
  mkdir -p "$(dirname "$KS")"
  keytool -genkeypair -keystore "$KS" -storepass android -keypass android -alias androiddebugkey \
    -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=S6F0M Debug,O=S6F0M,C=US" >/dev/null 2>&1
fi
"$BT/apksigner" sign --ks "$KS" --ks-key-alias androiddebugkey --ks-pass pass:android --key-pass pass:android \
  --out dist/S6F0M-Workbench.apk "$WORK/aligned.apk"
"$BT/apksigner" verify --verbose --print-certs dist/S6F0M-Workbench.apk
ls -l dist/S6F0M-Workbench.apk
