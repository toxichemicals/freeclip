#!/data/data/com.termux/files/usr/bin/sh
# Build freeclip for Linux, Windows and Android from Termux.
#
#   ./build_termux.sh [--debug] [--zip] [--list] TARGET...
#
# TARGET is  all  |  OS  |  OS-ARCH   (case-insensitive)
#   OS    linux, windows, android
#   ARCH  x86_64 (amd64, x64) | x86 (i686, i386) | aarch64 (arm64) | arm (armv7)
#
# Examples:  ./build_termux.sh linux-x86_64
#            ./build_termux.sh Windows-arm64 Android-aarch64
#            ./build_termux.sh linux            (every Linux arch)
#            ./build_termux.sh all              (everything, then one .zip)
#
# Everything that is not native to this device is built with -Zbuild-std, so
# std is compiled by Termux's own rustc and always matches it. Linux and
# Windows go through Zig (cargo-zigbuild). Android arm64 is native (no NDK).
# The other Android arches need an NDK that runs on Termux: set ANDROID_NDK_HOME.
#
# Results are copied to dist/. `all` (or --zip) also writes
# dist/freeclip-v<version>-all.zip, compressed with zip -9.
set -eu
cd "$(dirname "$0")"

: "${PREFIX:?run this inside Termux}"
: "${TMPDIR:=$PREFIX/tmp}"
export TMPDIR
mkdir -p "$TMPDIR"
PATH="$HOME/.cargo/bin:$PATH"
export PATH
# Never inherit these: they would break the native builds.
unset RUSTC_BOOTSTRAP CARGO_UNSTABLE_BUILD_STD

ALL_TARGETS="linux-x86_64 linux-x86 linux-aarch64 linux-arm windows-x86_64 windows-x86 windows-aarch64 android-aarch64 android-arm android-x86_64 android-x86"
BUILD_STD="std,panic_abort"
GLIBC=2.28
BF="$PWD/android-host-bfiles"
API=${ANDROID_PLATFORM_API:-34}

DEBUG=0
ZIP=0
LIST=0
ALLREQ=0
WANTED=""
ZIG_READY=0
ANDROID_READY=0
BUILT=""

usage() {
    cat <<'EOF'
usage: ./build_termux.sh [--debug] [--zip] [--list] TARGET...

TARGET:  all | OS | OS-ARCH        (case-insensitive)
  OS     linux, windows, android
  ARCH   x86_64 (amd64, x64) | x86 (i686, i386) | aarch64 (arm64) | arm (armv7)

  all         every target below, then one max-compressed .zip in dist/
  linux       every Linux arch (same for windows, android)
  linux-x86   one target

Targets: linux-{x86_64,x86,aarch64,arm}  windows-{x86_64,x86,aarch64}
         android-{aarch64,arm,x86_64,x86}

--debug  debug profile        --zip   also zip the results (implied by all)
--list   show what would be built, then exit

Android arches other than the device's own need ANDROID_NDK_HOME (an NDK that
runs on Termux). Without it they are skipped.
EOF
}

norm_arch() {
    case "$1" in
        x86_64|amd64|x64) echo x86_64 ;;
        x86|i686|i386|386) echo x86 ;;
        aarch64|arm64|armv8) echo aarch64 ;;
        arm|armv7|armv7a|armv7l|armeabi-v7a) echo arm ;;
        *) echo "" ;;
    esac
}

# Print the OS-ARCH names a command-line word stands for.
expand() {
    case "$1" in
        all) echo "$ALL_TARGETS" ;;
        linux|windows|android)
            for x in $ALL_TARGETS; do
                case "$x" in "$1"-*) printf '%s ' "$x" ;; esac
            done
            echo ;;
        *-*)
            os=${1%%-*}
            ar=$(norm_arch "${1#*-}")
            if [ -z "$ar" ]; then
                echo "unknown architecture in '$1'" >&2
                return 1
            fi
            case " $ALL_TARGETS " in
                *" $os-$ar "*) echo "$os-$ar" ;;
                *) echo "'$1' is not a supported target" >&2; return 1 ;;
            esac ;;
        *) echo "unknown target '$1'" >&2; return 1 ;;
    esac
}

triple_for() {
    case "$1" in
        linux-x86_64)    echo x86_64-unknown-linux-gnu ;;
        linux-x86)       echo i686-unknown-linux-gnu ;;
        linux-aarch64)   echo aarch64-unknown-linux-gnu ;;
        linux-arm)       echo armv7-unknown-linux-gnueabihf ;;
        windows-x86_64)  echo x86_64-pc-windows-gnu ;;
        windows-x86)     echo i686-pc-windows-gnu ;;
        windows-aarch64) echo aarch64-pc-windows-gnullvm ;;
        android-aarch64) echo aarch64-linux-android ;;
        android-arm)     echo armv7-linux-androideabi ;;
        android-x86_64)  echo x86_64-linux-android ;;
        android-x86)     echo i686-linux-android ;;
    esac
}

abi_for() {
    case "$1" in
        aarch64) echo arm64-v8a ;;
        arm)     echo armeabi-v7a ;;
        x86_64)  echo x86_64 ;;
        x86)     echo x86 ;;
    esac
}

# ---------------------------------------------------------------- arguments

for a in "$@"; do
    case "$a" in
        --debug) DEBUG=1 ;;
        --zip) ZIP=1 ;;
        --list) LIST=1 ;;
        -h|--help) usage; exit 0 ;;
        -*) echo "unknown option '$a'" >&2; usage >&2; exit 2 ;;
        *)
            w=$(printf '%s' "$a" | tr 'A-Z' 'a-z')
            if [ "$w" = all ]; then ALLREQ=1; ZIP=1; fi
            list=$(expand "$w") || exit 2
            for x in $list; do
                case " $WANTED " in
                    *" $x "*) ;;
                    *) WANTED="$WANTED $x" ;;
                esac
            done ;;
    esac
done

if [ -z "$WANTED" ]; then
    echo "no target given; building android-aarch64 (see --help)"
    WANTED=" android-aarch64"
fi

HOST=$(rustc -vV | sed -n 's/^host: //p')

if [ "$LIST" = 1 ]; then
    echo "host: $HOST"
    for t in $WANTED; do
        tr3=$(triple_for "$t")
        if [ "$tr3" = "$HOST" ]; then how=native; else how=build-std; fi
        echo "$t -> $tr3 ($how)"
    done
    exit 0
fi

if [ "$DEBUG" = 1 ]; then
    profile=debug
    dbg=--debug
    relflag=
else
    profile=release
    dbg=
    relflag=--release
fi

# ------------------------------------------------------------------ helpers

# std source, needed for -Zbuild-std. Fetched once into rustc's sysroot.
rust_src() {
    sysroot=$(rustc --print sysroot)
    if [ -d "$sysroot/lib/rustlib/src/rust/library" ]; then
        return 0
    fi
    ver=$(rustc --version | cut -d' ' -f2)
    command -v xz >/dev/null 2>&1 || pkg install -y xz-utils || return 1
    tmp=$(mktemp -d) || return 1
    echo "Downloading rust-src $ver"
    curl -fL -o "$tmp/src.tar.xz" "https://static.rust-lang.org/dist/rust-src-$ver.tar.xz" || return 1
    tar -xf "$tmp/src.tar.xz" -C "$tmp" || return 1
    mkdir -p "$sysroot/lib/rustlib/src/rust" || return 1
    cp -r "$tmp/rust-src-$ver/rust-src/lib/rustlib/src/rust/library" \
        "$sysroot/lib/rustlib/src/rust/" || return 1
    rm -rf "$tmp"
}

zig_setup() {
    if [ "$ZIG_READY" = 1 ]; then return 0; fi
    command -v zig >/dev/null 2>&1 || pkg install -y zig || return 1
    command -v cargo-zigbuild >/dev/null 2>&1 || cargo install cargo-zigbuild || return 1
    rust_src || return 1
    ZIG_READY=1
}

# Needs: libc++ shim, android.jar, d8 (from R8), a JDK. All kept in $BF.
android_setup() {
    if [ "$ANDROID_READY" = 1 ]; then return 0; fi
    mkdir -p "$BF"

    # libc++ runtime: use the copy in the repo folder, else take Termux's.
    if [ ! -f "$BF/libc++_shared.so" ]; then
        [ -f "$PREFIX/lib/libc++_shared.so" ] || pkg install -y libc++ || return 1
        cp "$PREFIX/lib/libc++_shared.so" "$BF/" || return 1
    fi
    # oboe-sys asks the linker for libc++_static, which Termux does not have.
    printf 'INPUT(-lc++_shared)\n' > "$BF/libc++_static.so"

    # android.jar (for aapt2 and javac), from Google's SDK platform package.
    jar="$BF/android-$API.jar"
    if [ ! -f "$jar" ]; then
        url=${ANDROID_PLATFORM_URL:-}
        if [ -z "$url" ]; then
            for idx in repository2-3.xml repository2-2.xml repository2-1.xml; do
                name=$(curl -fsSL "https://dl.google.com/android/repository/$idx" 2>/dev/null |
                    grep -o "platform-$API[A-Za-z0-9._-]*\.zip" | head -n 1) || name=
                if [ -n "$name" ]; then
                    url="https://dl.google.com/android/repository/$name"
                    break
                fi
            done
        fi
        if [ -z "$url" ]; then
            echo "Could not find platform $API; set ANDROID_PLATFORM_URL" >&2
            return 1
        fi
        tmp=$(mktemp -d) || return 1
        echo "Downloading $url"
        curl -fL -o "$tmp/platform.zip" "$url" || return 1
        unzip -q -j -o "$tmp/platform.zip" '*/android.jar' -d "$tmp" || return 1
        mv "$tmp/android.jar" "$jar" || return 1
        rm -rf "$tmp"
    fi

    # javac compiles the Java; d8 (inside Google's R8 jar) makes the dex.
    command -v javac >/dev/null 2>&1 || pkg install -y openjdk-17 || return 1
    if [ ! -f "$BF/r8.jar" ]; then
        maven=https://dl.google.com/dl/android/maven2/com/android/tools/r8
        ver=$(curl -fsSL "$maven/maven-metadata.xml" |
            sed -n 's:.*<release>\(.*\)</release>.*:\1:p' | head -n 1) || ver=
        if [ -z "$ver" ]; then
            echo "Could not find the R8 version" >&2
            return 1
        fi
        echo "Downloading R8 $ver"
        curl -fL -o "$BF/r8.jar" "$maven/$ver/r8-$ver.jar" || return 1
    fi
    printf '#!/bin/sh\nexec java -cp "%s" com.android.tools.r8.D8 "$@"\n' "$BF/r8.jar" > "$BF/d8"
    chmod +x "$BF/d8"
    ANDROID_READY=1
}

# xtask looks for the NDK compiler in toolchains/llvm/prebuilt/linux-x86_64.
# A Termux NDK keeps it under another name, so link that name to it.
ndk_check() {
    if [ -z "${ANDROID_NDK_HOME:-}" ]; then
        echo "ANDROID_NDK_HOME is not set (needs an NDK that runs on Termux); skipping" >&2
        return 2
    fi
    p="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt"
    if [ ! -d "$p/linux-x86_64" ]; then
        d=$(ls -d "$p"/*/ 2>/dev/null | head -n 1) || d=
        if [ -z "$d" ]; then
            echo "No toolchain found in $p" >&2
            return 1
        fi
        ln -s "$(basename "$d")" "$p/linux-x86_64" || return 1
    fi
}

# --------------------------------------------------------------- one target

# Returns 0 = built, 2 = skipped, anything else = failed.
build_one() {
    name=$1
    os=${name%%-*}
    arch=${name#*-}
    triple=$(triple_for "$name")
    # `set -e` is off inside this function (it runs in an `if`), so every
    # step has its own `|| return 1`.

    case "$os" in
    android)
        android_setup || return 1
        abi=$(abi_for "$arch")
        if [ "$triple" = "$HOST" ]; then
            # Native: Termux's rustc and clang, no NDK.
            env LIBRARY_PATH="$BF${LIBRARY_PATH:+:$LIBRARY_PATH}" \
                ANDROID_LIBCXX_SHARED="$BF/libc++_shared.so" \
                ANDROID_JAR="$BF/android-$API.jar" D8="$BF/d8" \
                "$XTASK" build "$triple" $dbg || return 1
        else
            ndk_check || return $?
            rust_src || return 1
            env -u ANDROID_HOME -u ANDROID_SDK_ROOT \
                ANDROID_JAR="$BF/android-$API.jar" D8="$BF/d8" \
                RUSTC_BOOTSTRAP=1 CARGO_UNSTABLE_BUILD_STD="$BUILD_STD" \
                "$XTASK" build "$triple" $dbg || return 1
        fi
        out="freeclip-android-$arch.apk"
        cp "target/apk/freeclip-$abi.apk" "dist/$out" || return 1
        ;;
    linux|windows)
        zig_setup || return 1
        if [ "$triple" = armv7-unknown-linux-gnueabihf ]; then
            # xtask only pins glibc for triples ending in linux-gnu.
            env RUSTC_BOOTSTRAP=1 CARGO_UNSTABLE_BUILD_STD="$BUILD_STD" \
                cargo zigbuild -p freeclip --target "$triple.$GLIBC" $relflag || return 1
        else
            env RUSTC_BOOTSTRAP=1 CARGO_UNSTABLE_BUILD_STD="$BUILD_STD" \
                "$XTASK" build "$triple" $dbg || return 1
        fi
        if [ "$os" = windows ]; then
            out="freeclip-windows-$arch.exe"
            cp "target/$triple/$profile/freeclip.exe" "dist/$out" || return 1
        else
            out="freeclip-linux-$arch"
            cp "target/$triple/$profile/freeclip" "dist/$out" || return 1
        fi
        ;;
    esac
    BUILT="$BUILT $out"
}

# --------------------------------------------------------------------- main

# xtask is built natively, before any build-std variable is set.
cargo build -q -p xtask
XTASK="$PWD/target/debug/xtask"
mkdir -p dist

OK=""
FAILED=""
SKIPPED=""
for t in $WANTED; do
    echo
    echo "=== $t ($(triple_for "$t")) ==="
    rc=0
    build_one "$t" || rc=$?
    case "$rc" in
        0) OK="$OK $t" ;;
        2) SKIPPED="$SKIPPED $t" ;;
        *) FAILED="$FAILED $t" ;;
    esac
done

echo
echo "==== summary ===="
if [ -n "$OK" ]; then echo "built:   $OK"; fi
if [ -n "$SKIPPED" ]; then echo "skipped: $SKIPPED"; fi
if [ -n "$FAILED" ]; then echo "FAILED:  $FAILED"; fi

if [ "$ZIP" = 1 ] && [ -n "$BUILT" ]; then
    command -v zip >/dev/null 2>&1 || pkg install -y zip
    version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -n 1)
    if [ "$ALLREQ" = 1 ]; then label=all; else label=bundle; fi
    zipname="freeclip-v$version-$label.zip"
    rm -f "dist/$zipname"
    # Only this run's files, never stale ones. Unix modes are kept (no -X).
    (cd dist && zip -9 -q "$zipname" $BUILT)
    echo "zip:     dist/$zipname"
fi

if [ -n "$OK" ]; then echo "files in dist/:$BUILT"; fi
if [ -n "$FAILED" ]; then exit 1; fi
exit 0
