#!/bin/sh
# Exercise the default NetBSD build without contacting a registry or installing plugins.
set -eu

if [ "$#" -ne 2 ]; then
    echo "Usage: $0 <lla-binary> <expected-version>" >&2
    exit 2
fi
case "$1" in
    /*) binary=$1 ;;
    *)  binary=$PWD/$1 ;;
esac
expected=$2
if [ ! -x "$binary" ]; then
    echo "Missing or non-executable CLI at $binary" >&2
    exit 1
fi

scratch=$(mktemp -d "${TMPDIR:-/tmp}/lla-netbsd.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
export HOME="$scratch/home" NO_COLOR=1
export XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME/.cache" XDG_DATA_HOME="$HOME/.local/share"
export LLA_PLUGIN_DATA_DIR="$HOME/plugin-data"
mkdir -p "$HOME" "$scratch/files"
cd "$scratch/files"
printf 'test\n' > input.rs

version=$("$binary" --version)
if [ "$version" != "lla $expected" ]; then
    echo "Expected lla $expected, got $version" >&2
    exit 1
fi
echo "$version"
"$binary" --help >/dev/null
"$binary" upgrade --help > ../upgrade.txt
for option in --channel preview stable --version --path; do
    grep -qF -e "$option" ../upgrade.txt
done
"$binary" --color never . > ../listing.txt
grep -qxF 'input.rs' ../listing.txt
"$binary" --json . > ../listing.json
grep -qF '"name":"input.rs"' ../listing.json
grep -qF '"size_bytes":5' ../listing.json

"$binary" doctor --json > ../doctor.json
grep -qF 'netbsd x86_64' ../doctor.json
grep -qF 'native true' ../doctor.json
grep -qF 'WASM false' ../doctor.json
"$binary" plugin search file_hash > ../catalog.txt
grep -qF 'file_hash' ../catalog.txt
grep -qF 'source installation required' ../catalog.txt
if "$binary" install --prebuilt file_hash > ../prebuilt.txt 2>&1; then
    echo 'NetBSD unexpectedly accepted prebuilt plugins' >&2
    exit 1
fi
grep -qF 'Unsupported platform for prebuilt plugins: netbsd-x86_64' ../prebuilt.txt
if "$binary" . --sort cyclomatic_complexity > ../sort.txt 2>&1; then
    echo 'Sorting by a missing plugin field unexpectedly succeeded' >&2
    exit 1
fi
grep -qF 'lla install --git' ../sort.txt
if grep -qF -e '--prebuilt' ../sort.txt; then
    echo 'NetBSD unexpectedly recommended prebuilt plugins' >&2
    exit 1
fi
echo 'NetBSD CLI smoke tests passed'
