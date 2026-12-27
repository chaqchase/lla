#!/usr/bin/env bash

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
test_dir="$(mktemp -d)"
trap 'rm -rf "$test_dir"' EXIT

mkdir -p "$test_dir/bin"

cat >"$test_dir/bin/uname" <<'EOF'
#!/usr/bin/env bash
case "${1:-}" in
    -s) printf '%s\n' Linux ;;
    -m) printf '%s\n' x86_64 ;;
    *) exit 1 ;;
esac
EOF

cat >"$test_dir/bin/curl" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

output=""
url=""
while (( $# > 0 )); do
    case "$1" in
        -o)
            output="$2"
            shift 2
            ;;
        http://*|https://*)
            url="$1"
            shift
            ;;
        *)
            shift
            ;;
    esac
done

printf '%s\n' "$url" >>"$MOCK_CURL_LOG"
case "$url" in
    */releases/latest)
        printf '%s\n' "$MOCK_STABLE"
        ;;
    */releases\?per_page=100)
        printf '%s\n' "$MOCK_RELEASES"
        ;;
    */SHA256SUMS)
        printf '%s  %s\n' "$MOCK_SHA256" lla-linux-amd64 >"$output"
        if [[ "${MOCK_DUPLICATE:-}" == yes ]]; then
            printf '%s *%s\n' "$MOCK_SHA256" lla-linux-amd64 >>"$output"
        fi
        ;;
    */lla-linux-amd64)
        printf '%s\n' 'fake lla binary' >"$output"
        ;;
    *)
        printf 'Unexpected curl URL: %s\n' "$url" >&2
        exit 1
        ;;
esac
EOF

cat >"$test_dir/bin/sudo" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$MOCK_SUDO_LOG"
EOF

chmod +x "$test_dir/bin/uname" "$test_dir/bin/curl" "$test_dir/bin/sudo"

if command -v sha256sum >/dev/null 2>&1; then
    mock_sha256="$(printf '%s\n' 'fake lla binary' | sha256sum | awk '{print $1}')"
else
    mock_sha256="$(printf '%s\n' 'fake lla binary' | shasum -a 256 | awk '{print $1}')"
fi

export PATH="$test_dir/bin:$PATH"
export MOCK_SUDO_LOG="$test_dir/sudo.log" MOCK_CURL_LOG="$test_dir/curl.log"
export MOCK_STABLE='{"tag_name":"v0.9.3","prerelease":false,"draft":false}' MOCK_SHA256="$mock_sha256"
export MOCK_RELEASES='[
    {"draft":false,"prerelease":true,"tag_name":"v0.9.4-preview.99"},
    {"draft":false,"prerelease":true,"tag_name":"v0.10.0-preview.10"},
    {"draft":false,"prerelease":true,"tag_name":"v0.10.0-preview.9"},
    {"draft":true,"prerelease":true,"tag_name":"v1.0.0-preview.1"},
    {"draft":true,"prerelease":false,"tag_name":"v1.0.0"},
    {"draft":false,"prerelease":false,"tag_name":"v0.9.4"}
]'

output="$test_dir/install.log"
latest=https://api.github.com/repos/chaqchase/lla/releases/latest
releases='https://api.github.com/repos/chaqchase/lla/releases?per_page=100'
download=https://github.com/chaqchase/lla/releases/download

run_installer() {
    local mode="$1"
    shift
    : >"$MOCK_SUDO_LOG"
    : >"$MOCK_CURL_LOG"
    if [[ "$mode" == direct ]]; then
        bash "$repo_root/install.sh" "$@" >"$output" 2>&1
    else
        bash -s -- "$@" <"$repo_root/install.sh" >"$output" 2>&1
    fi
}

expect_install() {
    local tag="$1" endpoint="$2"
    shift 2
    run_installer "$@"
    grep -Fq "lla $tag has been installed successfully!" "$output"
    grep -Fq 'mv ' "$MOCK_SUDO_LOG"
    printf '%s\n' "$endpoint" "$download/$tag/lla-linux-amd64" "$download/$tag/SHA256SUMS" \
        | diff -u - "$MOCK_CURL_LOG"
}

expect_failure() {
    local message="$1" endpoint="$2"
    shift 2
    if run_installer direct "$@"; then
        printf 'Unexpected install success for %s\n' "$*" >&2
        exit 1
    fi
    grep -Fq "$message" "$output"
    [[ ! -s "$MOCK_SUDO_LOG" ]]
    [[ "$(cat "$MOCK_CURL_LOG")" == "$endpoint" ]]
}

bash -n "$repo_root/install.sh"
expect_install v0.9.3 "$latest" direct
expect_install v0.9.3 "$latest" piped
expect_install v0.9.3 "$latest" direct --channel stable
expect_install v0.10.0-preview.10 "$releases" direct --channel=preview
expect_install v0.10.0-preview.10 "$releases" piped --channel preview

run_installer direct --help
grep -Fq -- '--channel stable|preview' "$output"
[[ ! -s "$MOCK_CURL_LOG" && ! -s "$MOCK_SUDO_LOG" ]]
expect_failure 'Usage' '' --channel
expect_failure 'Usage' '' --channel preview --channel stable
expect_failure 'Usage' '' --unknown
expect_failure 'Expected --channel' '' --channel beta
MOCK_STABLE='{"tag_name":"v1.0.0-preview.1"}' expect_failure 'Expected a stable release tag' "$latest"
MOCK_STABLE='{"tag_name":"v1.0.0","prerelease":true}' expect_failure 'Expected a stable release tag' "$latest"

bad_checksum_calls="$(printf '%s\n' "$releases" "$download/v0.10.0-preview.10/lla-linux-amd64" \
    "$download/v0.10.0-preview.10/SHA256SUMS")"
MOCK_DUPLICATE=yes expect_failure 'Checksum verification failed' "$bad_checksum_calls" --channel preview
MOCK_SHA256=bad expect_failure 'Checksum verification failed' "$bad_checksum_calls" --channel preview

for invalid in '[]' \
    '[{"tag_name":"v1.0.0-preview.1","draft":true,"prerelease":true}]' \
    '[{"tag_name":"v1.0.0-preview.1","draft":false,"prerelease":false}]' \
    '[{"tag_name":"v1.0.0-preview.1","prerelease":true}]' \
    '[{"tag_name":"v1.0.0-preview.1","draft":false,"prerelease":"true"}]' \
    '[{"tag_name":"v1.0.0-preview.1","draft":false,"prerelease":true},{"tag_name":"v1.0.0","draft":false,"prerelease":false}]' \
    '[{"tag_name":"v1.0.0-preview.1","draft":false,"prerelease":true},{"tag_name":"v1.0.1","draft":false,"prerelease":false}]'; do
    MOCK_RELEASES="$invalid" expect_failure 'No current preview' "$releases" --channel preview
done
for tag in v01.0.0-preview.1 v1.00.0-preview.1 v1.0.00-preview.1 v1.0.0-preview.0 \
    v1.0.0-preview.01 v1.0.0-preview.1-extra v1.0.0-beta.1 v1.0.0; do
    MOCK_RELEASES="[{\"tag_name\":\"$tag\",\"draft\":false,\"prerelease\":true}]" \
        expect_failure 'No current preview' "$releases" --channel preview
done
MOCK_RELEASES='not JSON' expect_failure 'Failed to read preview releases' "$releases" --channel preview
MOCK_RELEASES='{}' expect_failure 'Failed to read preview releases' "$releases" --channel preview
MOCK_RELEASES="[$(printf 'null,%.0s' {1..100}){\"tag_name\":\"v1.0.0-preview.1\",\"draft\":false,\"prerelease\":true}]" \
    expect_failure 'No current preview' "$releases" --channel preview

# Exercise missing Python without changing the host installation.
ln -s "$(command -v bash)" "$test_dir/bin/bash"
if PATH="$test_dir/bin" run_installer direct --channel preview; then
    exit 1
fi
grep -Fq 'Python 3 is required' "$output"
[[ ! -s "$MOCK_CURL_LOG" && ! -s "$MOCK_SUDO_LOG" ]]

sourced_output="$(bash -c 'source "$1"; printf sourced' _ "$repo_root/install.sh")"
[[ "$sourced_output" == sourced ]]

printf '%s\n' 'install.sh tests passed'
