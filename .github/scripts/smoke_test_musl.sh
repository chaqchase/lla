#!/usr/bin/env bash

set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "Usage: $0 <lla-musl-binary>" 1>&2
  exit 2
fi

binary="$(realpath "$1")"
if [[ ! -x "$binary" ]]; then
  echo "Musl binary is not executable: $binary" 1>&2
  exit 1
fi

fixture_dir="$(mktemp -d)"
trap 'rm -rf "$fixture_dir"' EXIT
export HOME="$fixture_dir/home"
mkdir -p "$HOME" "$fixture_dir/files/subdir"
printf 'needle in a haystack\n' > "$fixture_dir/files/example.txt"
printf 'another file\n' > "$fixture_dir/files/subdir/other.txt"
tar -C "$fixture_dir/files" -czf "$fixture_dir/example.tar.gz" .

"$binary" init --default >/dev/null
config_file="$HOME/.config/lla/config.toml"
sed 's/enabled_plugins = \[\]/enabled_plugins = ["missing_plugin"]/' \
  "$config_file" >"$config_file.tmp"
mv "$config_file.tmp" "$config_file"

"$binary" "$fixture_dir/files" >/dev/null 2>"$fixture_dir/missing-plugin.stderr"
grep -qF \
  'Warning: Enabled plugin not found: missing_plugin' \
  "$fixture_dir/missing-plugin.stderr"
sed 's/enabled_plugins = \["missing_plugin"\]/enabled_plugins = []/' \
  "$config_file" >"$config_file.tmp"
mv "$config_file.tmp" "$config_file"

"$binary" "$fixture_dir/files" >/dev/null 2>"$fixture_dir/default.stderr"
[[ ! -s "$fixture_dir/default.stderr" ]]
"$binary" "$fixture_dir/files" --long >/dev/null 2>"$fixture_dir/long.stderr"
[[ ! -s "$fixture_dir/long.stderr" ]]
"$binary" "$fixture_dir/files" --table >/dev/null 2>"$fixture_dir/table.stderr"
[[ ! -s "$fixture_dir/table.stderr" ]]
"$binary" "$fixture_dir/files" --json >"$fixture_dir/listing.json" 2>"$fixture_dir/json.stderr"
[[ ! -s "$fixture_dir/json.stderr" ]]
grep -q 'example.txt' "$fixture_dir/listing.json"
"$binary" "$fixture_dir/files" --csv >"$fixture_dir/listing.csv" 2>"$fixture_dir/csv.stderr"
[[ ! -s "$fixture_dir/csv.stderr" ]]
grep -q 'example.txt' "$fixture_dir/listing.csv"
"$binary" "$fixture_dir/files" --filter 'glob:*.txt' --print0 >"$fixture_dir/filtered"
printf '%s\0' "$fixture_dir/files/example.txt" >"$fixture_dir/expected"
cmp "$fixture_dir/expected" "$fixture_dir/filtered"
"$binary" "$fixture_dir/files" --search needle >"$fixture_dir/search.txt"
grep -q 'needle' "$fixture_dir/search.txt"
"$binary" "$fixture_dir/example.tar.gz" --long >"$fixture_dir/archive.txt"
grep -q 'example.txt' "$fixture_dir/archive.txt"
"$binary" config show-effective >/dev/null
"$binary" theme preview default >/dev/null

"$binary" list-plugins >/dev/null
"$binary" plugin doctor >"$fixture_dir/plugin-doctor.txt"
grep -q 'Plugin Platform v3 diagnostics' "$fixture_dir/plugin-doctor.txt"

# Check multi-root framing, exact comparisons and local inspection without network access.
"$binary" "$fixture_dir/files" "$fixture_dir/files/subdir" --csv >"$fixture_dir/multiple.csv"
[[ "$(grep -c '^path,' "$fixture_dir/multiple.csv")" == 1 ]]
"$binary" snapshot save "$fixture_dir/files" --hash --output "$fixture_dir/inventory.json" >/dev/null
printf 'needle in a haystacK\n' >"$fixture_dir/files/example.txt"
"$binary" snapshot diff "$fixture_dir/inventory.json" "$fixture_dir/files" --json | grep -q '"content"'
"$binary" project "$fixture_dir/files" --json | grep -q '"ecosystems"'
"$binary" doctor --json >"$fixture_dir/doctor.json"
grep -q 'config.global' "$fixture_dir/doctor.json"
grep -q 'native false' "$fixture_dir/doctor.json"
"$binary" plugin search file_hash >"$fixture_dir/catalog.txt"
grep -q 'unavailable on static musl' "$fixture_dir/catalog.txt"
echo "Static musl CLI smoke tests passed"
