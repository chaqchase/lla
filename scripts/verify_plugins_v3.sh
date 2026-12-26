#!/usr/bin/env bash

set -euo pipefail

cd "$(dirname "$0")/.."

if [[ $# -lt 1 || $# -gt 2 ]]; then
  echo "Usage: $0 <packaged-plugin-directory> [release-cli]" 1>&2
  exit 2
fi

HOST_TRIPLE=$(rustc -vV | sed -n 's/^host: \(.*\)$/\1/p')
TEST_ROOT=$(mktemp -d)
trap 'rm -rf "$TEST_ROOT"' EXIT
TEST_HOME="$TEST_ROOT/home"
mkdir "$TEST_HOME"
PACKAGE_DIR="$TEST_ROOT/plugins"
python3 scripts/verify_plugin_archives.py "$1" --extract "$PACKAGE_DIR"

if [[ $# -eq 2 ]]; then
  LLA_BIN="$2"
  if [[ ! -x "$LLA_BIN" ]]; then
    echo "Missing or non-executable release binary: $LLA_BIN" >&2
    exit 1
  fi
else
  cargo build --locked -p lla --features wasm-plugins
  LLA_BIN=target/debug/lla
  if [[ "$HOST_TRIPLE" == *windows* ]]; then
    LLA_BIN+=.exe
  fi
fi

# Package verification runs WASM components with exactly their declared
# permissions without persisting release-test grants in the archive.
WASM_FIXTURE_DIR="$PACKAGE_DIR/fixture_wasm"
WASM_FIXTURE_MANIFEST="sdk/tests/fixtures/wasm_component/plugin.toml"
WASM_FIXTURE_ARTIFACT="sdk/tests/fixtures/wasm_component/target/wasm32-wasip2/release/fixture_wasm.wasm"
if ! rustup target list --installed --toolchain stable | grep -Fxq wasm32-wasip2; then
  rustup target add wasm32-wasip2 --toolchain stable >/dev/null
fi
WASM_RUSTC=$(rustup which rustc --toolchain stable)
RUSTC="$WASM_RUSTC" rustup run stable cargo build --release --target-dir sdk/tests/fixtures/wasm_component/target \
  --manifest-path sdk/tests/fixtures/wasm_component/Cargo.toml \
  --target wasm32-wasip2
mkdir -p "$WASM_FIXTURE_DIR"
cp "$WASM_FIXTURE_MANIFEST" "$WASM_FIXTURE_DIR/plugin.toml"
cp "$WASM_FIXTURE_ARTIFACT" "$WASM_FIXTURE_DIR/fixture_wasm.wasm"
python3 - "$WASM_FIXTURE_DIR" <<'PY'
import hashlib
import pathlib
import sys

package_dir = pathlib.Path(sys.argv[1])
artifact = package_dir / "fixture_wasm.wasm"
manifest = package_dir / "plugin.toml"
checksums = (
    '[files]\n'
    f'"fixture_wasm.wasm" = "{hashlib.sha256(artifact.read_bytes()).hexdigest()}"\n'
    f'"plugin.toml" = "{hashlib.sha256(manifest.read_bytes()).hexdigest()}"\n'
)
(package_dir / "checksums.toml").write_text(checksums)
PY

GRANTS_PATH="$PACKAGE_DIR/plugin-grants.toml"
python3 - "$PACKAGE_DIR" "$GRANTS_PATH" <<'PY'
import json
import pathlib
import sys
import tomllib

package_dir = pathlib.Path(sys.argv[1])
grants_path = pathlib.Path(sys.argv[2])
lines = ["schema_version = 1", ""]
for manifest_path in sorted(package_dir.glob("*/plugin.toml")):
    manifest = tomllib.loads(manifest_path.read_text())
    if manifest["plugin"].get("runtime", "native") != "wasm-component":
        continue
    plugin = manifest["plugin"]
    permissions = manifest.get("permissions", {})
    plugin_id = json.dumps(plugin["id"])
    lines.extend([
        f"[plugins.{plugin_id}]",
        f"version = {json.dumps(plugin['version'])}",
        "",
        f"[plugins.{plugin_id}.permissions]",
        "filesystem = " + json.dumps(permissions.get("filesystem", [])),
        "network = " + json.dumps(permissions.get("network", [])),
        "process = " + str(permissions.get("process", False)).lower(),
        "clipboard = " + str(permissions.get("clipboard", False)).lower(),
        "open_url = " + str(permissions.get("open_url", False)).lower(),
        "",
    ])
grants_path.write_text("\n".join(lines))
PY
if [[ "$HOST_TRIPLE" == *windows* ]]; then
  if command -v cygpath >/dev/null 2>&1; then
    TEST_HOME_NATIVE=$(cygpath -w "$TEST_HOME")
  else
    TEST_HOME_NATIVE="$TEST_HOME"
  fi
  export HOME="$TEST_HOME_NATIVE"
  export USERPROFILE="$TEST_HOME_NATIVE"
  export APPDATA="$TEST_HOME_NATIVE\\AppData\\Roaming"
  export LOCALAPPDATA="$TEST_HOME_NATIVE\\AppData\\Local"
else
  export HOME="$TEST_HOME"
fi
export XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME/.cache" XDG_DATA_HOME="$HOME/.local/share"
expected=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"], end="")')
version=$("$LLA_BIN" --version)
version=${version%$'\r'}
if [[ "$version" != "lla $expected" ]]; then
  echo "Expected lla $expected, got $version" >&2
  exit 1
fi
echo "Verifying extracted archives with $LLA_BIN ($version)"
"$LLA_BIN" --plugins-dir "$PACKAGE_DIR" plugin doctor

if [[ -d "$PACKAGE_DIR/file_hash" ]]; then
  "$LLA_BIN" --plugins-dir "$PACKAGE_DIR" \
    plugin run file_hash help --output json >/dev/null
  HASH_FIXTURE="$TEST_HOME/hash-fixture"
  mkdir -p "$HASH_FIXTURE"
  printf 'abc' > "$HASH_FIXTURE/abc.txt"
  "$LLA_BIN" --plugins-dir "$PACKAGE_DIR" \
    --enable-plugin file_hash --json "$HASH_FIXTURE" | python3 -c '
import json
import sys

entries = json.load(sys.stdin)
fields = entries[0]["plugin"]
assert fields["sha1"] == "a9993e364706816aba3e25717850c26c9cd0d89d"
assert fields["sha256"] == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
'
fi

QUERY_FIXTURE="$TEST_HOME/query-fixture"
mkdir -p "$QUERY_FIXTURE"
printf 'fn empty() {}\n' > "$QUERY_FIXTURE/empty.rs"
printf 'if x { while y {} }\n' > "$QUERY_FIXTURE/branches.rs"
printf 'if y {}\n' > "$QUERY_FIXTURE/alpha.rs"
printf 'if y {\n    while x {\n        if z {}\n    }\n}\n' > "$QUERY_FIXTURE/another.rs"
printf 'plain text\n' > "$QUERY_FIXTURE/other.txt"
for view in --long --grid --table; do
  "$LLA_BIN" --plugins-dir "$PACKAGE_DIR" --enable-plugin code_complexity \
    --where 'cyclomatic_complexity >= 1' --where 'cyclomatic_complexity < 10' \
    --sort cyclomatic_complexity -r "$view" --json "$QUERY_FIXTURE" | python3 -c '
import json
import sys

entries = json.load(sys.stdin)
assert [(e["name"], e["plugin"]["cyclomatic_complexity"]) for e in entries] == [("another.rs", 3), ("branches.rs", 2), ("alpha.rs", 1)]
assert all(type(e["plugin"]["cyclomatic_complexity"]) is int for e in entries)
'
done

WASM_LIST_FIXTURE="$TEST_HOME/wasm-list-fixture"
mkdir -p "$WASM_LIST_FIXTURE"
printf 'wasm' > "$WASM_LIST_FIXTURE/fixture.txt"
"$LLA_BIN" --plugins-dir "$PACKAGE_DIR" \
  --enable-plugin fixture_wasm --json "$WASM_LIST_FIXTURE" | python3 -c '
import json
import sys

entries = json.load(sys.stdin)
assert len(entries) == 1
assert entries[0]["name"] == "fixture.txt"
'
