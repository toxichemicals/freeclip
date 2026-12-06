#!/data/data/com.termux/files/usr/bin/sh
# Build Android APKs natively on device via ./build_termux.sh android and
# upload them to a selected GitHub release.
#
# Usage:
#   ./compile-release-native.sh [v1.1.0] [--debug]
set -eu
cd "$(dirname "$0")"

: "${PREFIX:?run this inside Termux}"
PATH="$HOME/.cargo/bin:$PATH"
export PATH

TAG=""
DBG=""
for arg in "$@"; do
    case "$arg" in
        --debug) DBG="--debug" ;;
        -h|--help)
            echo "usage: ./compile-release-native.sh [TAG] [--debug]"
            exit 0
            ;;
        -*)
            echo "unknown option: $arg" >&2
            exit 2
            ;;
        *)
            if [ -z "$TAG" ]; then
                TAG="$arg"
            else
                echo "unexpected argument: $arg" >&2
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

