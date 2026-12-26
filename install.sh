#!/usr/bin/env bash

set -euo pipefail

RED='\033[0;31m'
GREEN='\033[0;32m'
BLUE='\033[0;34m'
NC='\033[0m'

usage() {
    printf '%s\n' \
        'Usage: bash install.sh [--channel stable|preview]' \
        '       curl -fsSL https://raw.githubusercontent.com/chaqchase/lla/v0.9.4-preview.1/install.sh | bash -s -- --channel preview' \
        'Stable is the default. Preview requires Python 3 and never falls back to stable.'
}

print_step() {
    echo -e "${BLUE}==>${NC} $1"
}

print_success() {
    echo -e "${GREEN}==>${NC} $1"
}

print_error() {
    echo -e "${RED}==>${NC} $1"
}

detect_platform() {
    OS="$(uname -s)"
    ARCH="$(uname -m)"

    case "$OS" in
        Linux)     OS="linux" ;;
        Darwin)    OS="macos" ;;
        NetBSD)    OS="netbsd" ;;
        *)
            print_error "Unsupported operating system: $OS"
            exit 1
            ;;
    esac

    case "$ARCH" in
        x86_64)  ARCH="amd64" ;;
        amd64)   ARCH="amd64" ;;
        aarch64) ARCH="arm64" ;;
        arm64)   ARCH="arm64" ;;
        i386)    ARCH="i686" ;;
        i686)    ARCH="i686" ;;
        *)
            print_error "Unsupported architecture: $ARCH"
            exit 1
            ;;
    esac

    if [ "$OS" = "netbsd" ] && [ "$ARCH" != "amd64" ]; then
        print_error "Official NetBSD binaries are available only for amd64"
        exit 1
    fi

    LIBC=""
    if [ "$OS" = "linux" ]; then
        if { command -v ldd >/dev/null 2>&1 && ldd --version 2>&1 | grep -qi musl; } \
            || compgen -G '/lib/ld-musl-*.so.1' >/dev/null; then
            LIBC="musl"
            if [ "$ARCH" = "i686" ]; then
                print_error "Static musl binaries are available only for amd64 and arm64"
                exit 1
            fi
        else
            LIBC="gnu"
        fi
    fi

    if [ "$LIBC" = "musl" ]; then
        PLATFORM="lla-${OS}-${ARCH}-musl"
    else
        PLATFORM="lla-${OS}-${ARCH}"
    fi
}

get_latest_version() {
    local json stable_tag='^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
    local unpublished='"(draft|prerelease)"[[:space:]]*:[[:space:]]*true'
    json="$(curl -fsSL https://api.github.com/repos/chaqchase/lla/releases/latest)"
    VERSION="$(printf '%s\n' "$json" | sed -nE 's/.*"tag_name"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/p')"
    if [[ ! "$VERSION" =~ $stable_tag || "$json" =~ $unpublished ]]; then
        print_error "Expected a stable release tag such as v1.2.3"
        exit 1
    fi
}

get_preview_version() {
    if ! command -v python3 >/dev/null 2>&1; then
        print_error "Python 3 is required for the preview channel"
        exit 1
    fi
    # Parse complete release records so flags and tags cannot come from different releases.
    if ! VERSION="$(curl -fsSL 'https://api.github.com/repos/chaqchase/lla/releases?per_page=100' | python3 -I -c '
import json, re, sys

try:
    releases = json.load(sys.stdin)
except ValueError:
    sys.exit(1)
if not isinstance(releases, list):
    sys.exit(1)

tag = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-preview\.([1-9][0-9]*))?")
stable = preview = ()
selected = None
for release in releases[:100]:
    if not isinstance(release, dict) or release.get("draft") is not False:
        continue
    name = release.get("tag_name")
    match = tag.fullmatch(name) if isinstance(name, str) else None
    if not match:
        continue
    version = tuple(map(int, match.groups("0")))
    if not version[3] and release.get("prerelease") is False:
        stable = max(stable, version[:3])
    elif version[3] and release.get("prerelease") is True and version > preview:
        preview, selected = version, name
if selected and preview[:3] > stable:
    print(selected)
')"; then
        print_error "Failed to read preview releases"
        exit 1
    fi
    if [[ -z "$VERSION" ]]; then
        print_error "No current preview is available in the latest 100 releases"
        exit 1
    fi
}

download_binary() {
    print_step "Downloading lla ${VERSION} for ${OS}-${ARCH}..."
    
    DOWNLOAD_URL="https://github.com/chaqchase/lla/releases/download/${VERSION}/${PLATFORM}"
    TMP_DIR="$(mktemp -d)"
    trap 'rm -rf "$TMP_DIR"' EXIT

    if ! curl -fsSL "$DOWNLOAD_URL" -o "${TMP_DIR}/lla"; then
        print_error "Failed to download binary"
        exit 1
    fi
}

verify_checksum() {
    print_step "Verifying checksum..."
    
    CHECKSUM_URL="https://github.com/chaqchase/lla/releases/download/${VERSION}/SHA256SUMS"
    if ! curl -fsSL "$CHECKSUM_URL" -o "${TMP_DIR}/SHA256SUMS"; then
        print_error "Failed to download checksum manifest (SHA256SUMS)"
        exit 1
    fi

    expected="$(awk -v asset="$PLATFORM" '
        NF == 2 && ($2 == asset || $2 == "*" asset) {
            sub(/^sha256:/, "", $1)
            print $1
        }
    ' "${TMP_DIR}/SHA256SUMS")"

    if [ -z "$expected" ]; then
        print_error "No checksum entry found for ${PLATFORM} in SHA256SUMS"
        exit 1
    fi

    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "${TMP_DIR}/lla" | awk '{print $1}')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 256 "${TMP_DIR}/lla" | awk '{print $1}')"
    elif command -v sha256 >/dev/null 2>&1; then
        actual="$(sha256 -q "${TMP_DIR}/lla")"
    else
        print_error "No supported SHA-256 checksum utility is available"
        exit 1
    fi

    actual_lc="$(printf '%s' "$actual" | tr '[:upper:]' '[:lower:]')"
    expected_lc="$(printf '%s' "$expected" | tr '[:upper:]' '[:lower:]')"
    if [ "$actual_lc" != "$expected_lc" ]; then
        print_error "Checksum verification failed"
        print_error "Expected: ${expected}"
        print_error "Actual:   ${actual}"
        exit 1
    fi
}

install_binary() {
    print_step "Installing lla to /usr/local/bin..."
    
    sudo mkdir -p /usr/local/bin
    sudo chmod +x "${TMP_DIR}/lla"
    sudo mv "${TMP_DIR}/lla" /usr/local/bin/
    rm -rf "$TMP_DIR"
    trap - EXIT
    print_success "lla ${VERSION} has been installed successfully!"
    print_success "Run 'lla init' to create your configuration file"
}

main() {
    local channel=stable
    if [[ $# -eq 1 && ( "$1" == --help || "$1" == -h ) ]]; then
        usage
        return 0
    elif [[ $# -eq 2 && "$1" == --channel ]]; then
        channel="$2"
    elif [[ $# -eq 1 && "$1" == --channel=* ]]; then
        channel="${1#--channel=}"
    elif [[ $# -ne 0 ]]; then
        usage >&2
        return 2
    fi
    if [[ "$channel" != stable && "$channel" != preview ]]; then
        print_error "Expected --channel stable or --channel preview"
        return 2
    fi

    print_step "Installing lla..."
    if ! command -v curl >/dev/null 2>&1; then
        print_error "curl is required but not installed"
        exit 1
    fi

    detect_platform
    if [[ "$channel" == preview ]]; then
        get_preview_version
    else
        get_latest_version
    fi
    download_binary
    verify_checksum
    install_binary
}

if [[ -z "${BASH_SOURCE[0]:-}" || "${BASH_SOURCE[0]}" == "$0" ]]; then
    main "$@"
fi
