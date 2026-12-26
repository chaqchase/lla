#!/usr/bin/env bash
# Build from downloaded binaries and verify the same package payloads in CI and Release.
set -euo pipefail
cd "$(dirname "$0")/../.."
source .github/scripts/release_helpers.sh

VERSION="$(workspace_version)"
export VERSION
validate_semver_tag "v$VERSION"
if [[ "${RELEASE_VERSION:-$VERSION}" != "$VERSION" ]]; then
  echo "Package version does not match the release" >&2
  exit 1
fi
if [[ "$(release_channel "v$VERSION")" == preview ]]; then
  echo "Preview builds use GitHub assets only. Skipping OS packages."
  exit 0
fi
require_cmd envsubst docker sha256sum
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
mkdir -p packages

# The hosted package runner is Linux amd64. Other hosts can supply a verified local nFPM.
if [[ -z "${NFPM_BIN:-}" ]]; then
  curl -fsSL --retry 3 https://github.com/goreleaser/nfpm/releases/download/v2.49.2/nfpm_2.49.2_Linux_x86_64.tar.gz -o "$scratch/nfpm.tar.gz"
  echo "494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15  $scratch/nfpm.tar.gz" | sha256sum --check
  tar -xzf "$scratch/nfpm.tar.gz" -C "$scratch" nfpm
  NFPM_BIN="$scratch/nfpm"
fi
"$NFPM_BIN" --version

verify_install() {
  local image=$1 package=$2 binary=$3 digest
  digest="$(sha256sum "$binary" | cut -d' ' -f1)"
  docker run --rm --pull always --network none --platform "linux/$ARCH" \
    -v "$PWD/$package:/test.${package##*.}:ro" -e VERSION -e DIGEST="$digest" "$image" sh -ec '
      if [ -f /test.apk ]; then
        apk add --no-network --allow-untrusted /test.apk
      else
        dpkg -i /test.deb
      fi
      test "$(lla --version)" = "lla $VERSION"
      test "$(sha256sum /usr/bin/lla | cut -d" " -f1)" = "$DIGEST"
      mkdir /fixture
      echo ok > /fixture/example.txt
      lla --json /fixture | grep -q "example.txt"
    '
}

if [[ $# == 0 ]]; then set -- amd64 arm64 i686; fi
for label in "$@"; do
  case "$label" in
    amd64) ARCH=amd64; DEB_ARCH=amd64; RPM_ARCH=x86_64; APK_ARCH=x86_64 ;;
    arm64) ARCH=arm64; DEB_ARCH=arm64; RPM_ARCH=aarch64; APK_ARCH=aarch64 ;;
    i686)  ARCH=386;   DEB_ARCH=i386;  RPM_ARCH=i686;   APK_ARCH=x86 ;;
    *) echo "Unknown architecture $label" >&2; exit 2 ;;
  esac
  export ARCH RPM_ARCH BINARY_PATH
  BINARY_PATH="core_binaries/lla-linux-$label"
  deb="packages/lla_${VERSION}_${DEB_ARCH}.deb"
  apk="packages/lla-${VERSION}-r0.${APK_ARCH}.apk"
  config="$scratch/nfpm.yaml"
  envsubst < nfpm.yaml > "$config"
  "$NFPM_BIN" pkg --config "$config" --packager deb --target "$deb"
  "$NFPM_BIN" pkg --config "$config" --packager rpm --target "packages/lla-$VERSION-1.$RPM_ARCH.rpm"
  "$NFPM_BIN" pkg --config "$config" --packager archlinux --target "packages/lla-$VERSION-1-$RPM_ARCH.pkg.tar.zst"
  verify_install debian:bookworm-slim "$deb" "$BINARY_PATH"

  BINARY_PATH="$BINARY_PATH-musl"
  envsubst < nfpm.yaml > "$config"
  printf '\nrelease: "r0"\n' >> "$config"
  "$NFPM_BIN" pkg --config "$config" --packager apk --target "$apk"
  verify_install alpine:3.23 "$apk" "$BINARY_PATH"
done
