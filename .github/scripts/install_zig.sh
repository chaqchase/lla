#!/usr/bin/env bash
set -euo pipefail

target="${1:?expected Linux target}"
python3 -m venv "$RUNNER_TEMP/zig"
"$RUNNER_TEMP/zig/bin/pip" install "ziglang==$ZIG_VERSION"
echo "$RUNNER_TEMP/zig/bin" >> "$GITHUB_PATH"
cargo install cargo-zigbuild --version "$CARGO_ZIGBUILD_VERSION" --locked

# Zig 0.15.2 rejects the Cortex-A53 linker option added in Rust 1.101.
# Keep both Linux ARM64 targets on the tested compiler until Zig accepts it.
if [[ "$target" == aarch64-unknown-linux-* ]]; then
  rustup toolchain install 1.100.0 --profile minimal --target "$target" --no-self-update
  echo "RUSTUP_TOOLCHAIN=1.100.0" >> "$GITHUB_ENV"
fi
