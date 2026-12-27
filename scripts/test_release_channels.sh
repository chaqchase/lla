#!/usr/bin/env bash
# Exercise preparation against throwaway manifests. Stub all publication tools.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export GITHUB_REPOSITORY=test/lla
export MOCK_LOG="$tmp/calls" MOCK_INVENTORY="$tmp/releases"
unset GH_TOKEN GITHUB_TOKEN CRATES_IO_TOKEN CARGO_REGISTRY_TOKEN RELEASE_VERSION RELEASE_CHANGELOG
mkdir -p "$tmp/bin" "$tmp/repo/.github/scripts"
for cmd in git cargo curl docker; do
  cat >"$tmp/bin/$cmd" <<'STUB'
#!/bin/sh
echo "unexpected $0" >>"$MOCK_LOG"
exit 97
STUB
done
cat >"$tmp/bin/gh" <<'MOCK'
#!/usr/bin/env bash
set -eu
if [[ "$1" == api && "$2" == */releases/latest ]]; then
  cat "$MOCK_INVENTORY"
  exit "${MOCK_GH_EXIT:-0}"
fi
if [[ "$1" == api && "$2" == --paginate && "$3" == --slurp ]]; then
  cat "$MOCK_INVENTORY"
  exit "${MOCK_GH_EXIT:-0}"
fi
printf '%s\n' "$*" >>"$MOCK_LOG"
MOCK
chmod +x "$tmp"/bin/*
export PATH="$tmp/bin:$PATH"
cp .github/scripts/{release_helpers.sh,release_inventory.py,prepare_release.sh,package_linux.sh} "$tmp/repo/.github/scripts/"
cp .github/workflows/release.yml "$tmp/repo/"
for manifest in Cargo.toml {lla,utils,sdk,macros}/Cargo.toml plugins/*/{plugin,Cargo}.toml; do
  mkdir -p "$tmp/repo/$(dirname "$manifest")"
  cp "$manifest" "$tmp/repo/$manifest"
done
cd "$tmp/repo"
source .github/scripts/release_helpers.sh
reject() {
  if ( "$@" ) >"$tmp/rejection" 2>&1; then
    echo "Unexpected success for $*" >&2
    exit 1
  fi
}

for invalid in 1.2.3 v1.2 v01.2.3 v1.02.3 v1.2.03 v1.2.3+meta v1.2.3-beta.1 \
  v1.2.3-preview v1.2.3-preview.0 v1.2.3-preview.01 v1.2.3-preview.-1 v1.2.3-preview.2+foo; do
  reject validate_semver_tag "$invalid"
done
[[ "$(release_channel v0.9.4)" == stable ]]
[[ "$(release_channel v0.9.4-preview.10)" == preview ]]
echo "PASS strict stable and preview tags"

(
  sha=0123456789abcdef0123456789abcdef01234567
  tag=v0.9.4-preview.10
  GITHUB_REF="refs/heads/preview/$tag"
  git() {
    case "$*" in
      "ls-remote --exit-code origin $GITHUB_REF") printf '%s\t%s\n' "${REMOTE_SHA:-$sha}" "$GITHUB_REF" ;;
      'rev-parse HEAD') printf '%s\n' "${HEAD_SHA:-$sha}" ;;
      *) exit 97 ;;
    esac
  }
  verify_preview_source "$tag" "$sha"
  reject verify_preview_source v0.9.4 "$sha"
  reject verify_preview_source v0.9.4-preview.11 "$sha"
  reject verify_preview_source "$tag" deadbeef
  GITHUB_REF=refs/heads/main reject verify_preview_source "$tag" "$sha"
  HEAD_SHA=bad reject verify_preview_source "$tag" "$sha"
  REMOTE_SHA=bad reject verify_preview_source "$tag" "$sha"
  printf '%s\n' '{"draft":false,"prerelease":false,"tag_name":"v0.9.3"}' >"$MOCK_INVENTORY"
  [[ "$(latest_stable_tag)" == v0.9.3 ]]
  MOCK_GH_EXIT=1 reject latest_stable_tag
  for response in '{}' '{"draft":true,"prerelease":false,"tag_name":"v0.9.3"}' \
    '{"draft":false,"prerelease":true,"tag_name":"v0.9.4-preview.1"}' \
    '{"draft":false,"prerelease":false,"tag_name":"v0.9.4-preview.1"}'; do
    printf '%s\n' "$response" >"$MOCK_INVENTORY"
    reject latest_stable_tag
  done
)
echo "PASS isolated preview branch, exact commit and stable release protection"

printf '# Changelog\n\n## [Unreleased]\n\n- New change\n\n## [0.9.3]\n\n- Old change\n' >CHANGELOG.md
cp CHANGELOG.md "$tmp/original"
RELEASE_VERSION=v0.9.4-preview.1 bash .github/scripts/prepare_release.sh
RELEASE_VERSION=0.9.4-preview.10 bash .github/scripts/prepare_release.sh
cmp CHANGELOG.md "$tmp/original"
[[ "$(workspace_version)" == 0.9.4-preview.10 ]]
bash .github/scripts/package_linux.sh
write_expected_assets 0.9.4-preview.10 preview
[[ "$(sort -u preview | wc -l)" -eq 24 ]]
[[ "$(grep -c '^plugins-' preview)" -eq 12 ]]
[[ "$(grep -c '^lla-' preview)" -eq 10 ]]
grep -Fxq themes.zip preview
grep -Fxq SHA256SUMS preview
mkdir artifacts
while read -r file; do
  if [[ $file != SHA256SUMS ]]; then echo "$file" >"artifacts/$file"; fi
done < preview
reject check_expected_files preview artifacts
generate_checksums artifacts artifacts/SHA256SUMS
check_expected_files preview artifacts
(cd artifacts && sha256sum -c SHA256SUMS >/dev/null)
echo damaged >>artifacts/lla-linux-amd64
if (cd artifacts && sha256sum -c SHA256SUMS >/dev/null 2>&1); then exit 1; fi
create_release_notes v0.9.4-preview.10 0.9.4-preview.10 artifacts/SHA256SUMS notes
grep -Fq 'lla upgrade --version v0.9.4-preview.10 --path ./lla-preview' notes
grep -Fq 'v0.9.4-preview.10/CHANGELOG.md' notes
grep -Fq 'v0.9.4-preview.10/SHA256SUMS' notes
grep -q 'channel stable' notes
if grep -q 'Old change' notes; then exit 1; fi
RELEASE_VERSION=0.9.4 bash .github/scripts/prepare_release.sh
grep -Fq '## [0.9.4] - ' CHANGELOG.md
[[ "$(grep -c 'New change' CHANGELOG.md)" == 1 ]]
create_release_notes v0.9.4 0.9.4 artifacts/SHA256SUMS stable-notes
grep -q 'New change' stable-notes
if grep -Eq 'Old change|channel stable' stable-notes; then exit 1; fi
write_expected_assets 0.9.4 stable
[[ "$(sort -u stable | wc -l)" -eq 36 ]]
[[ "$(comm -13 <(sort preview) <(sort stable) | wc -l)" -eq 12 ]]
printf '# Changelog\n' >CHANGELOG.md
RELEASE_VERSION=0.9.5-preview.1 RELEASE_CHANGELOG='- Fallback notes' bash .github/scripts/prepare_release.sh
grep -Fxq '## [Unreleased]' CHANGELOG.md
changelog_text 0.9.5-preview.1 | grep -q 'Fallback notes'
printf '## [Unreleased]\n\n## [0.9.4]\n- Old\n' >CHANGELOG.md
reject validate_changelog_section 0.9.5-preview.1
echo "PASS preview preparation preserves notes, stable promotion includes them once, exact assets and checksum tampering"

: >"$MOCK_LOG"
tag=v0.9.4-preview.10
echo '[[{"tag_name":"v0.9.3","draft":false,"prerelease":false}],[{"tag_name":"v0.9.4-preview.9","draft":false,"prerelease":true}]]' >"$MOCK_INVENTORY"
ensure_release_exists "$tag" "Preview" notes
grep -Fq "release create $tag --verify-tag --draft --prerelease --latest=false" "$MOCK_LOG"
reject publish_release "$tag" "Preview" notes
reject crate_version_published lla 0.9.4-preview.10
if grep -q 'unexpected' "$MOCK_LOG"; then exit 1; fi
echo '[[{"tag_name":"v0.9.4-preview.10","draft":true,"prerelease":true}]]' >"$MOCK_INVENTORY"
ensure_release_exists "$tag" "Preview" notes
grep -Fq "release edit $tag --draft --prerelease --latest=false" "$MOCK_LOG"
publish_release "$tag" "Preview" notes
grep -Fq -- '--draft=false --prerelease --latest=false' "$MOCK_LOG"
echo '[[{"tag_name":"v0.9.4","draft":true,"prerelease":false}]]' >"$MOCK_INVENTORY"
publish_release v0.9.4 "Stable" stable-notes
grep -Fq -- '--draft=false --prerelease=false --latest' "$MOCK_LOG"
for release in \
  '{"tag_name":"v0.9.4-preview.10","draft":false,"prerelease":true}' \
  '{"tag_name":"v0.9.4-preview.10","draft":true,"prerelease":false}' \
  '{"tag_name":"v0.9.4","draft":false,"prerelease":false}' \
  '{"tag_name":"v0.10.0-preview.1","draft":false,"prerelease":true}' \
  '{"tag_name":"v0.9.4-preview.11","draft":false,"prerelease":true}'; do
  echo "[[],[$release]]" >"$MOCK_INVENTORY"
  reject require_unpublished_release "$tag"
done
echo '[[{"tag_name":"v0.10.0","draft":false,"prerelease":false}]]' >"$MOCK_INVENTORY"
reject require_unpublished_release v0.9.4
echo '[[]]' >"$MOCK_INVENTORY"
MOCK_GH_EXIT=1 reject require_unpublished_release "$tag"
echo "PASS published release, wrong channel, supersession, failed inventory and draft recovery rules"

# Read the actual workflow conditions without executing any workflow command.
python3 - <<'PY'
from pathlib import Path
import ast
import re

workflow = Path('release.yml').read_text()
jobs = dict(re.findall(r'^  (\w+):\n(.*?)(?=^  \w+:\n|\Z)', workflow.split('\njobs:\n')[1], re.M | re.S))
assert 'verify_preview_source "$tag" "$RELEASE_SHA"' in jobs['validate']
assert 'verify_preview_source "$RELEASE_TAG" "$PREVIEW_SHA"' in jobs['publish_release']
assert 'uses: ./.github/workflows/ci.yml' in jobs['quality']
assert 'source_sha: ${{ needs.validate.outputs.release_sha }}' in jobs['quality']
assert 'STABLE_BEFORE=' in jobs['publish_release']
assert jobs['publish_release'].count('stable="$(latest_stable_tag)"') == 3
for name in ['publish_crates', 'build_packages']:
    assert "    if: needs.validate.outputs.release_channel == 'stable'\n" in jobs[name]
assert 'if [[ "$channel" == stable ]]; then\n            validate_crates_io_state' in jobs['validate']
assert '[[ "$channel" == stable ]] && crate_version_published' in jobs['validate']


def boolean(node):
    if isinstance(node, ast.Constant) and isinstance(node.value, bool):
        return node.value
    if isinstance(node, ast.BoolOp):
        operation = all if isinstance(node.op, ast.And) else any
        return operation(boolean(value) for value in node.values)
    raise AssertionError(f"Unexpected gate expression {node!r}")


def permits(job, channel, statuses, cancelled=False):
    expr = jobs[job].split('    if: |\n')[1].split('    needs:')[0]
    expr = ' '.join(expr.split()).replace('!cancelled()', str(not cancelled))
    expr = expr.replace('&&', ' and ').replace('||', ' or ')
    expr = re.sub(r"needs.validate.outputs.release_channel == '(\w+)'",
                  lambda m: str(channel == m[1]), expr)
    expr = re.sub(r"needs\.(\w+)\.result == '(\w+)'",
                  lambda m: str(statuses[m[1]] == m[2]), expr)
    return boolean(ast.parse(expr.strip(), mode='eval').body)


for job, optional in [('collect_assets', 'build_packages'), ('publish_release', 'publish_crates')]:
    dependencies = jobs[job].split('    needs: [')[1].split(']')[0].split(', ')
    for channel in ['stable', 'preview']:
        expected = dict.fromkeys(dependencies, 'success')
        if channel == 'preview':
            expected[optional] = 'skipped'
        assert permits(job, channel, expected)
        assert not permits(job, 'unknown', expected)
        assert not permits(job, channel, expected, cancelled=True)
        for name in dependencies:
            for state in {'success', 'skipped', 'cancelled', 'failure'} - {expected[name]}:
                assert not permits(job, channel, {**expected, name: state}), (name, state)
print("PASS every release gate blocks unexpected skips, cancellation and failures")
PY
