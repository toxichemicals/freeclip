#!/data/data/com.termux/files/usr/bin/sh
# Build the Android APK inside Termux (no NDK). Usage: ./build_termux.sh [xtask args]
# Default is `cargo xtask build android`; e.g. ./build_termux.sh android --debug
set -eu
cd "$(dirname "$0")"

: "${PREFIX:?run this inside Termux}"
dir=android-host-bfiles
mkdir -p "$dir"

# libc++ runtime: use the copy in the repo folder, else take Termux's.
if [ ! -f "$dir/libc++_shared.so" ]; then
    [ -f "$PREFIX/lib/libc++_shared.so" ] || pkg install -y libc++
    cp "$PREFIX/lib/libc++_shared.so" "$dir/"
fi

# oboe-sys asks the linker for libc++_static, which Termux does not have. A
# linker script with that name pointing at the shared copy satisfies it.
printf 'INPUT(-lc++_shared)\n' > "$dir/libc++_static.so"

# android.jar (needed by aapt2 to compile the manifest). It lives in the SDK
# platform package, not the NDK. Fetched once; the platform zip name is looked
# up in Google's SDK index. Override with ANDROID_PLATFORM_API (default 34) or
# ANDROID_PLATFORM_URL (a direct platform zip link).
api=${ANDROID_PLATFORM_API:-34}
jar="$dir/android-$api.jar"
if [ ! -f "$jar" ]; then
    url=${ANDROID_PLATFORM_URL:-}
    if [ -z "$url" ]; then
        for idx in repository2-3.xml repository2-2.xml repository2-1.xml; do
            name=$(curl -fsSL "https://dl.google.com/android/repository/$idx" 2>/dev/null |
                grep -o "platform-$api[A-Za-z0-9._-]*\.zip" | head -n 1) || name=
            [ -n "$name" ] && { url="https://dl.google.com/android/repository/$name"; break; }
        done
    fi
    [ -n "$url" ] || { echo "Could not find platform $api; set ANDROID_PLATFORM_URL" >&2; exit 1; }
    tmp=$(mktemp -d)
    echo "Downloading $url"
    curl -fL -o "$tmp/platform.zip" "$url"
    unzip -q -j -o "$tmp/platform.zip" '*/android.jar' -d "$tmp"
    mv "$tmp/android.jar" "$jar"
    rm -rf "$tmp"
fi

# Java is compiled with javac and converted to dex with d8. Termux has no SDK
# build-tools, so d8 comes from Google's R8 jar, which contains it.
command -v javac >/dev/null 2>&1 || pkg install -y openjdk-17
if [ ! -f "$dir/r8.jar" ]; then
    maven=https://dl.google.com/dl/android/maven2/com/android/tools/r8
    ver=$(curl -fsSL "$maven/maven-metadata.xml" | sed -n 's:.*<release>\(.*\)</release>.*:\1:p' | head -n 1)
    [ -n "$ver" ] || { echo "Could not find the R8 version" >&2; exit 1; }
    echo "Downloading R8 $ver"
    curl -fL -o "$dir/r8.jar" "$maven/$ver/r8-$ver.jar"
fi
printf '#!/bin/sh\nexec java -cp "%s" com.android.tools.r8.D8 "$@"\n' "$PWD/$dir/r8.jar" > "$dir/d8"
chmod +x "$dir/d8"

# Link against libc++ (oboe-sys wants libc++_static) and bundle it in the APK.
export LIBRARY_PATH="$PWD/$dir${LIBRARY_PATH:+:$LIBRARY_PATH}"
export ANDROID_LIBCXX_SHARED="$PWD/$dir/libc++_shared.so"
export ANDROID_JAR="$PWD/$jar"
export D8="$PWD/$dir/d8"

[ $# -gt 0 ] || set -- android
exec cargo xtask build "$@"
