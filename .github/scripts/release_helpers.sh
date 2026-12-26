#!/usr/bin/env bash

set -euo pipefail

if [[ -n "${GITHUB_TOKEN:-}" && -z "${GH_TOKEN:-}" ]]; then
  export GH_TOKEN="$GITHUB_TOKEN"
fi

require_cmd() {
  local missing=()
  for cmd in "$@"; do
    if ! command -v "$cmd" >/dev/null 2>&1; then
      missing+=("$cmd")
    fi
  done

  if [[ ${#missing[@]} -gt 0 ]]; then
    echo "::error::Missing required commands: ${missing[*]}" >&2
    exit 1
  fi
}

log_note() {
  echo "::notice::$*"
}

log_error() {
  echo "::error::$*" >&2
}

workspace_version() {
  awk '
    /^\[workspace\.package\]/ { in_section = 1; next }
    /^\[/ && in_section { exit }
    in_section && /^version[[:space:]]*=/ {
      gsub(/"/, "", $3)
      print $3
      exit
    }
  ' Cargo.toml
}

validate_semver_tag() {
  local tag="$1" number='(0|[1-9][0-9]*)'
  local pattern="^v${number}[.]${number}[.]${number}(-preview[.][1-9][0-9]*)?$"
  if [[ ! "$tag" =~ $pattern ]]; then
    log_error "Expected vX.Y.Z or vX.Y.Z-preview.N with a positive preview number and no leading zeroes."
    exit 1
  fi
}

release_channel() {
  validate_semver_tag "$1"
  if [[ "$1" == *-preview.* ]]; then
    echo preview
  else
    echo stable
  fi
}

# A preview must come from a dedicated branch and the exact approved commit.
verify_preview_source() {
  local tag="$1" sha="$2" remote ref="refs/heads/preview/$1"
  validate_semver_tag "$tag"
  if [[ "$tag" != *-preview.* || "$GITHUB_REF" != "$ref" || ! "$sha" =~ ^[0-9a-f]{40}$ ]]; then
    log_error "Expected a matching preview branch, tag and full commit SHA"
    exit 1
  fi
  remote="$(git ls-remote --exit-code origin "$ref")" || exit 1
  if [[ "$remote" != "$sha"$'\t'"$ref" || "$(git rev-parse HEAD)" != "$sha" ]]; then
    log_error "The preview branch or checkout moved away from $sha"
    exit 1
  fi
}

latest_stable_tag() {
  local stable
  if ! stable="$(gh api "repos/$GITHUB_REPOSITORY/releases/latest" |
    jq -er 'select(.draft == false and .prerelease == false) | .tag_name')"; then
    log_error "Cannot confirm the current stable release"
    exit 1
  fi
  validate_semver_tag "$stable"
  [[ "$stable" != *-preview.* ]] || { log_error "Expected a stable Latest release"; exit 1; }
  printf '%s\n' "$stable"
}

validate_tag_on_main() {
  local tag="$1"
  local main_ref="${2:-origin/main}"

  require_cmd git

  git fetch --tags origin main >/dev/null 2>&1

  local tag_sha
  tag_sha="$(git rev-parse --verify "refs/tags/$tag^{commit}")"

  if ! git merge-base --is-ancestor "$tag_sha" "$main_ref"; then
    log_error "Tag $tag does not point to a commit reachable from $main_ref"
    exit 1
  fi
}

# Read the remote tag again before each irreversible publication step. An
# annotated tag's peeled commit takes precedence over its tag object ID.
verify_release_tag() {
  local tag="$1" expected_sha="$2" refs actual_sha
  refs="$(git ls-remote --exit-code --tags origin "refs/tags/$tag" "refs/tags/$tag^{}")"
  actual_sha="$(awk '/\^\{\}$/ { peeled=$1; next } { sha=$1 } END { print (peeled ? peeled : sha) }' <<<"$refs")"
  if [[ "$actual_sha" != "$expected_sha" ]]; then
    log_error "Tag $tag points to $actual_sha instead of approved commit $expected_sha"
    exit 1
  fi
}

# A failed lookup or an incompatible draft must stop publication.
require_unpublished_release() {
  local tag="$1" state
  validate_semver_tag "$tag"
  if ! state="$(gh api --paginate --slurp "repos/$GITHUB_REPOSITORY/releases?per_page=100" |
    python3 .github/scripts/release_inventory.py "$tag")"; then
    log_error "Could not validate the release inventory for $tag"
    exit 1
  fi
  case "$state" in
    new|draft) RELEASE_STATE="$state" ;;
    *) log_error "Invalid release state"; exit 1 ;;
  esac
}

changelog_text() {
  local version="$1" heading="$1"
  if [[ "$(release_channel "v$version")" == preview ]]; then
    heading=Unreleased
  fi
  awk -v heading="[$heading]" '
    /^## [[:space:]]*\[/ { selected = ($2 == heading); if (selected) count++; next }
    selected { print; if ($0 ~ /[^[:space:]]/) body = 1 }
    END { if (count != 1 || !body) exit 1 }
  ' CHANGELOG.md
}

validate_changelog_section() {
  validate_semver_tag "v$1"
  if ! changelog_text "$1" >/dev/null; then
    log_error "Expected exactly one nonempty changelog section for $1 (Unreleased for previews)"
    exit 1
  fi
}

validate_release_versions() {
  local version="$1"
  local current_version version_pattern
  validate_semver_tag "v$version"

  version_pattern="${version//./[.]}"
  current_version="$(workspace_version)"
  if [[ "$current_version" != "$version" ]]; then
    log_error "Workspace version is $current_version, expected $version"
    exit 1
  fi

  if ! grep -Eq 'lla_plugin_interface = \{[^}]*version = "'"$version_pattern"'"' lla/Cargo.toml; then
    log_error "lla/Cargo.toml must depend on lla_plugin_interface $version"
    exit 1
  fi

  if ! grep -Eq 'lla_plugin_utils = \{[^}]*version = "'"$version_pattern"'"' lla/Cargo.toml; then
    log_error "lla/Cargo.toml must depend on lla_plugin_utils $version"
    exit 1
  fi

  if ! grep -Eq 'lla_plugin_sdk_macros = \{[^}]*version = "'"$version_pattern"'"' sdk/Cargo.toml; then
    log_error "sdk/Cargo.toml must depend on lla_plugin_sdk_macros $version"
    exit 1
  fi

  if ! grep -Eq 'lla_plugin_interface = \{[^}]*version = "'"$version_pattern"'"' macros/Cargo.toml; then
    log_error "macros/Cargo.toml must depend on lla_plugin_interface $version"
    exit 1
  fi

  if ! grep -Eq 'lla_plugin_interface = \{[^}]*version = "'"$version_pattern"'"' utils/Cargo.toml; then
    log_error "utils/Cargo.toml must depend on lla_plugin_interface $version"
    exit 1
  fi

  if ! grep -Eq 'lla_plugin_sdk = \{[^}]*version = "'"$version_pattern"'"' utils/Cargo.toml; then
    log_error "utils/Cargo.toml must depend on lla_plugin_sdk $version"
    exit 1
  fi

  if ! grep -Eq 'lla_plugin_interface = \{[^}]*version = "'"$version_pattern"'"' Cargo.toml; then
    log_error "workspace dependencies must use lla_plugin_interface $version"
    exit 1
  fi

  if ! grep -Eq 'lla_plugin_sdk = \{[^}]*version = "'"$version_pattern"'"' Cargo.toml; then
    log_error "workspace dependencies must use lla_plugin_sdk $version"
    exit 1
  fi

  local manifest plugin_version
  while IFS= read -r manifest; do
    plugin_version="$(awk -F '"' '/^version[[:space:]]*=/ { print $2; exit }' "$manifest")"
    if [[ "$plugin_version" != "$version" ]]; then
      log_error "$manifest is version $plugin_version, expected $version"
      exit 1
    fi
  done < <(find plugins -mindepth 2 -maxdepth 2 -name Cargo.toml | sort)

  while IFS= read -r manifest; do
    plugin_version="$(awk -F '"' '/^version[[:space:]]*=/ { print $2; exit }' "$manifest")"
    if [[ "$plugin_version" != "$version" ]]; then
      log_error "$manifest is version $plugin_version, expected $version"
      exit 1
    fi
  done < <(find plugins -mindepth 2 -maxdepth 2 -name plugin.toml | sort)
}

crate_version_published() {
  local crate_name="$1"
  local version="$2"

  if [[ "$(release_channel "v$version")" != stable ]]; then
    log_error "Only stable versions use crates.io"
    exit 1
  fi
  require_cmd curl

  local status
  status="$(curl -A "lla-release-workflow" --retry 3 -sSL -o /dev/null -w '%{http_code}' "https://crates.io/api/v1/crates/${crate_name}/${version}")" || {
    log_error "Could not verify crates.io state for $crate_name $version"
    exit 1
  }
  case "$status" in
    200) return 0 ;;
    404) return 1 ;;
    *) log_error "Unexpected registry status $status for $crate_name $version"; exit 1 ;;
  esac
}

validate_crates_io_state() {
  local version="$1"
  local interface_published=false
  local macros_published=false
  local sdk_published=false
  local utils_published=false
  local cli_published=false

  if crate_version_published "lla_plugin_interface" "$version"; then
    interface_published=true
  fi
  if crate_version_published "lla_plugin_sdk_macros" "$version"; then
    macros_published=true
  fi
  if crate_version_published "lla_plugin_sdk" "$version"; then
    sdk_published=true
  fi
  if crate_version_published "lla_plugin_utils" "$version"; then
    utils_published=true
  fi
  if crate_version_published "lla" "$version"; then
    cli_published=true
  fi

  if [[ "$utils_published" == "true" && "$sdk_published" != "true" ]]; then
    log_error "lla_plugin_utils $version exists on crates.io before its SDK dependency"
    exit 1
  fi
  if [[ "$macros_published" == "true" && "$interface_published" != "true" ]]; then
    log_error "lla_plugin_sdk_macros $version exists on crates.io but lla_plugin_interface $version does not"
    exit 1
  fi
  if [[ "$sdk_published" == "true" && ( "$interface_published" != "true" || "$macros_published" != "true" ) ]]; then
    log_error "lla_plugin_sdk $version exists before its internal dependencies"
    exit 1
  fi

  if [[ "$cli_published" == "true" && ( "$interface_published" != "true" || "$macros_published" != "true" || "$sdk_published" != "true" || "$utils_published" != "true" ) ]]; then
    log_error "lla $version exists on crates.io before its internal dependencies; this release cannot resume safely"
    exit 1
  fi
}

write_expected_assets() {
  local version="$1"
  local output_file="$2"

  validate_semver_tag "v$version"
  cat > "$output_file" <<EOF
lla-linux-amd64
lla-linux-amd64-musl
lla-linux-arm64
lla-linux-arm64-musl
lla-linux-i686
lla-macos-amd64
lla-macos-arm64
lla-netbsd-amd64
lla-windows-amd64.exe
lla-windows-arm64.exe
plugins-linux-amd64.tar.gz
plugins-linux-amd64.zip
plugins-linux-arm64.tar.gz
plugins-linux-arm64.zip
plugins-linux-i686.tar.gz
plugins-linux-i686.zip
plugins-macos-amd64.tar.gz
plugins-macos-amd64.zip
plugins-macos-arm64.tar.gz
plugins-macos-arm64.zip
plugins-windows-amd64.zip
plugins-windows-arm64.zip
themes.zip
SHA256SUMS
EOF
  if [[ "$(release_channel "v$version")" == preview ]]; then
    return 0
  fi
  cat >> "$output_file" <<EOF
lla_${version}_amd64.deb
lla-${version}-1.x86_64.rpm
lla-${version}-r0.x86_64.apk
lla-${version}-1-x86_64.pkg.tar.zst
lla_${version}_arm64.deb
lla-${version}-1.aarch64.rpm
lla-${version}-r0.aarch64.apk
lla-${version}-1-aarch64.pkg.tar.zst
lla_${version}_i386.deb
lla-${version}-1.i686.rpm
lla-${version}-r0.x86.apk
lla-${version}-1-i686.pkg.tar.zst
EOF
}

check_expected_files() {
  local expected_file="$1"
  local asset_dir="$2"
  local missing_count=0
  local asset

  while IFS= read -r asset; do
    [[ -z "$asset" ]] && continue
    if [[ ! -f "$asset_dir/$asset" ]]; then
      log_error "Missing expected release asset: $asset"
      missing_count=$((missing_count + 1))
    fi
  done < "$expected_file"

  if [[ "$missing_count" -gt 0 ]]; then
    exit 1
  fi
}

generate_checksums() {
  local asset_dir="$1"
  local output_file="$2"

  require_cmd sha256sum

  (
    cd "$asset_dir"
    find . -maxdepth 1 -type f ! -name SHA256SUMS -print0 \
      | sort -z \
      | xargs -0 sha256sum \
      | sed 's|  \./|  |'
  ) > "$output_file"
}

create_release_notes() {
  local tag="$1"
  local version="$2"
  local checksums_file="$3"
  local output_file="$4"

  [[ "$tag" == "v$version" ]] || { log_error "Release notes tag mismatch"; exit 1; }
  validate_changelog_section "$version"
  if [[ "$(release_channel "$tag")" == preview ]]; then
    {
      echo 'Opt-in preview. [Stable downloads](https://github.com/chaqchase/lla/releases/latest) are unchanged.'
      echo
      echo "From 0.9.3, try a separate copy with \`lla upgrade --version $tag --path ./lla-preview\`. On Windows use \`.\\lla-preview.exe\`."
      echo
      echo "Use \`./lla-preview upgrade --channel stable\` to switch that copy back."
      echo
      echo "[Setup and testing](https://github.com/chaqchase/lla/blob/$tag/docs/getting-started.md#preview-channel) · [Changes](https://github.com/chaqchase/lla/blob/$tag/CHANGELOG.md#unreleased) · [Checksums](https://github.com/chaqchase/lla/releases/download/$tag/SHA256SUMS)"
    } > "$output_file"
    return
  fi
  {
    echo "# Release ${tag}"
    echo
    echo "## Changelog"
    echo
    changelog_text "$version"
    echo
    echo "## SHA256 Checksums"
    echo
    echo '```'
    cat "$checksums_file"
    echo '```'
  } > "$output_file"
}

ensure_release_exists() {
  local tag="$1" release_name="$2" notes_file="$3"
  local flags=(--prerelease=false)
  require_unpublished_release "$tag"
  if [[ "$(release_channel "$tag")" == preview ]]; then
    flags=(--prerelease --latest=false)
    release_name="Preview $tag"
  fi
  if [[ "$RELEASE_STATE" == draft ]]; then
    gh release edit "$tag" --draft "${flags[@]}" --title "$release_name" --notes-file "$notes_file"
  else
    gh release create "$tag" --verify-tag --draft "${flags[@]}" --title "$release_name" --notes-file "$notes_file"
  fi
}

asset_exists() {
  local tag="$1"
  local asset_name="$2"

  require_cmd gh jq

  gh release view "$tag" --json assets --jq '.assets[].name' 2>/dev/null | grep -Fxq "$asset_name"
}

upload_asset_if_missing() {
  local tag="$1"
  local asset_path="$2"
  local filename

  filename="$(basename "$asset_path")"
  if asset_exists "$tag" "$filename"; then
    log_note "Skipping existing asset $filename"
  else
    gh release upload "$tag" "$asset_path"
  fi
}

publish_release() {
  local tag="$1"
  local title="$2"
  local notes_file="$3"

  require_cmd gh

  require_unpublished_release "$tag"
  if [[ "$RELEASE_STATE" != draft ]]; then
    log_error "Expected a verified draft for $tag"
    exit 1
  fi
  local flags=(--prerelease=false --latest)
  if [[ "$(release_channel "$tag")" == preview ]]; then
    flags=(--prerelease --latest=false)
    title="Preview $tag"
  fi
  gh release edit "$tag" --title "$title" --notes-file "$notes_file" --draft=false "${flags[@]}"
}

dispatch_next_stage() {
  local event_type="$1"
  local tag="$2"
  local version="$3"

  if [[ -z "$event_type" ]]; then
    log_note "No dispatch event provided, skipping"
    return 0
  fi

  require_cmd gh jq

  log_note "Dispatching $event_type for $tag"

  # Build the full request body as JSON and pipe it to gh api
  # This ensures client_payload is sent as an object, not a string
  jq -nc \
    --arg event_type "$event_type" \
    --arg tag "$tag" \
    --arg version "$version" \
    '{event_type: $event_type, client_payload: {tag: $tag, version: $version}}' \
  | gh api "repos/${GITHUB_REPOSITORY}/dispatches" --input -
}
