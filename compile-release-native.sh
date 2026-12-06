#!/data/data/com.termux/files/usr/bin/sh
# Build Android APKs natively on device via ./build_termux.sh android with a
# persistent signing key, then upload them to a selected GitHub release.
#
# Usage:
#   ./compile-release-native.sh [TAG] [--debug] [--keystore PATH] [--pass PASS]
set -eu
cd "$(dirname "$0")"

: "${PREFIX:?run this inside Termux}"
PATH="$HOME/.cargo/bin:$PATH"
export PATH

DEFAULT_KS="$HOME/.android-keys/freeclip-release.keystore"
TAG=""
DBG=""
KS_PATH="${ANDROID_KEYSTORE:-}"
KS_PASS="${ANDROID_KEYSTORE_PASS:-}"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --debug)
            DBG="--debug"
            shift
            ;;
        --keystore)
            if [ "$#" -lt 2 ]; then
                echo "error: --keystore requires a file path" >&2
                exit 2
            fi
            KS_PATH="$2"
            shift 2
            ;;
        --pass)
            if [ "$#" -lt 2 ]; then
                echo "error: --pass requires a value" >&2
                exit 2
            fi
            KS_PASS="$2"
            shift 2
            ;;
        -h|--help)
            cat <<'EOF'
usage: ./compile-release-native.sh [TAG] [--debug] [--keystore PATH] [--pass PASS]

Builds Android APKs natively via ./build_termux.sh android using a persistent
keystore (defaults to ~/.android-keys/freeclip-release.keystore if present)
and uploads dist/freeclip-android-*.apk to the chosen GitHub release.
EOF
            exit 0
            ;;
        -*)
            echo "unknown option: $1" >&2
            exit 2
            ;;
        *)
            if [ -z "$TAG" ]; then
                TAG="$1"
                shift
            else
                echo "unexpected argument: $1" >&2
                exit 2
            fi
            ;;
    esac
done

command -v gh >/dev/null 2>&1 || {
    echo "error: 'gh' (GitHub CLI) is not installed; install it and run 'gh auth login'" >&2
    exit 1
}

if ! gh auth status >/dev/null 2>&1; then
    echo "error: not authenticated with GitHub CLI; run 'gh auth login'" >&2
    exit 1
fi

if [ -z "$KS_PATH" ] && [ -f "$DEFAULT_KS" ]; then
    KS_PATH="$DEFAULT_KS"
fi

if [ -n "$KS_PATH" ]; then
    if [ ! -f "$KS_PATH" ]; then
        echo "error: keystore file not found: $KS_PATH" >&2
        exit 1
    fi
    if [ -z "$KS_PASS" ]; then
        printf "Keystore password for %s: " "$KS_PATH"
        stty -echo 2>/dev/null || true
        IFS= read -r KS_PASS || KS_PASS=""
        stty echo 2>/dev/null || true
        printf '\n'
    fi
    if [ -z "$KS_PASS" ]; then
        echo "error: keystore password cannot be empty" >&2
        exit 1
    fi
    export ANDROID_KEYSTORE="$KS_PATH"
    export ANDROID_KEYSTORE_PASS="$KS_PASS"
    echo "Using persistent keystore: $ANDROID_KEYSTORE"
else
    echo "Warning: no persistent keystore found; xtask will use/create a debug keystore." >&2
fi

if [ -z "$TAG" ]; then
    version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -n 1)
    default_tag="v$version"
    releases=$(gh release list --limit 20 --json tagName --jq '.[].tagName' 2>/dev/null || true)
    if [ -n "$releases" ]; then
        echo "Available releases:"
        i=1
        for r in $releases; do
            printf '  %d) %s\n' "$i" "$r"
            i=$((i + 1))
        done
        printf "Select release tag or enter tag name [%s]: " "$default_tag"
        IFS= read -r choice || choice=""
        if [ -z "$choice" ]; then
            TAG="$default_tag"
        elif printf '%s' "$choice" | grep -Eq '^[0-9]+$'; then
            TAG=$(printf '%s\n' "$releases" | sed -n "${choice}p")
            if [ -z "$TAG" ]; then
                echo "error: invalid selection '$choice'" >&2
                exit 1
            fi
        else
            TAG="$choice"
        fi
    else
        printf "Release tag [%s]: " "$default_tag"
        IFS= read -r input_tag || input_tag=""
        TAG="${input_tag:-$default_tag}"
    fi
fi

if [ -z "$TAG" ]; then
    echo "error: no release tag selected" >&2
    exit 1
fi

./build_termux.sh $DBG android

apks=""
for f in dist/freeclip-android-*.apk; do
    if [ -f "$f" ]; then
        apks="$apks $f"
    fi
done

if [ -z "$apks" ]; then
    echo "error: no dist/freeclip-android-*.apk files found after build" >&2
    exit 1
fi

echo "Uploading Android APKs to release '$TAG':$apks"
# shellcheck disable=SC2086
gh release upload "$TAG" $apks --clobber
echo "Done uploading to $TAG."

