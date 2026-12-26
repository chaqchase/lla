#!/bin/sh
# Run inside the NetBSD guest. Do not let the host's other rustup targets
# turn this into a cross-build or a full toolchain bootstrap.
set -eu
cd "$(dirname "$0")/../.."
export RUSTUP_TOOLCHAIN=stable

if [ "$(uname -s)" != NetBSD ] || [ "$(uname -m)" != amd64 ]; then
    echo "Build lla-netbsd-amd64 inside an amd64 NetBSD guest" >&2
    exit 1
fi
compiler=$(rustc -vV)
printf '%s\n' "$compiler" | grep -Fx 'host: x86_64-unknown-netbsd'
# A failed dependency lookup is an error. Test the active graph rather than
# querying an optional package that Cargo may not have resolved.
deps=$(cargo tree --locked -p lla --edges normal,build --prefix none --format '{p}')
printf '%s\n' "$deps" | awk '
    $1 == "lla" && $2 ~ /^v[0-9]+\.[0-9]+\.[0-9]+/ { root = 1 }
    $1 ~ /^wasmtime(-|$)/ { print "Unexpected dependency: " $0; wasm = 1 }
    END { if (!root || wasm) exit 1 }
'
version=$(printf '%s\n' "$deps" | awk '$1 == "lla" { sub(/^v/, "", $2); print $2; exit }')
cargo build --locked --release -p lla
sh .github/scripts/smoke_test_netbsd.sh ./target/release/lla "$version"
cp target/release/lla lla-netbsd-amd64
