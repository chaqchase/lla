# Releasing the lla workspace

The CLI, plugin SDK crates, bundled plugin manifests, binaries, and documentation
are released from this repository under one product version and Git tag.

## Release units

The Cargo workspace contains:

1. `lla_plugin_interface`
2. `lla_plugin_sdk_macros`
3. `lla_plugin_sdk`
4. `lla_plugin_utils`
5. `lla`
6. The bundled plugin crates

Stable releases publish the first five crates to crates.io. Bundled native plugin packages
are built for GNU/Linux, macOS and Windows and attached to the GitHub release. The WIT
world is included in the SDK crate.

## Choose the channel

Use a reviewed PR for a stable release. A preview requires its own isolated branch and explicit approval. Preparing a preview creates no obligation to publish it or a stable release.

| Channel | Prepare Release input | GitHub assets | Distribution |
| --- | --- | --- | --- |
| Stable | `0.9.4` | 36 | Latest, five crates and 12 Linux packages |
| Preview | `0.9.4-preview.3` | 24 | Opt-in GitHub prerelease only |

Both inputs also accept the leading `v`. Use three numeric version parts without leading zeroes. Preview numbers start at 1 and increase numerically. Other suffixes, leading zeroes and build metadata are rejected. Check the existing release inventory before choosing a number. A published stable version supersedes previews for that version or earlier. A newer published preview also blocks a stale preview.

For a preview, keep the full list of pending changes under `## [Unreleased]`. Release notes come from that section at the reviewed tag. A new approved preview uses the next number. When the stable version is approved, prepare the plain version and the same changelog section will be promoted once. Check the preview installation using `lla upgrade --channel preview` only after publication. Return to stable with `lla upgrade --channel stable`.

Each preview contains 10 binaries, 12 matching plugin archives, `themes.zip` and `SHA256SUMS`. The workflow explicitly leaves Latest unchanged. Preview jobs skip crates.io state checks, publishing and Linux package creation. They retain the binary, plugin, platform, quality and checksum gates. Stable releases require successful package and crate jobs.

## Prepare a version

Keep implementation PRs free of the `release` label. Verify the integrated
candidate and obtain explicit approval before starting release preparation.
Check the remote tag, release inventory, CI capacity and, for stable versions, registry entries. Stop if the
version is occupied. Regenerate the plugin catalog and all five shell
completions with the workspace toolchain, then check the website preview.

For a local website review before version preparation, use the candidate version only in the website metadata. After preparation omit `--preview` so the generated version comes from the packaged binary. The second repository stays local until the matching public assets exist.

```bash
bash scripts/generate_plugins.sh
cargo build --locked -p lla
python3 scripts/generate_cli_reference.py target/debug/lla --website ../lla-website --preview 0.9.4
python3 scripts/capture_workflows.py target/debug/lla ../lla-website
python3 scripts/generate_cli_reference.py target/debug/lla --check
```

The terminal walkthrough needs Git, ripgrep, tmux and a UTF-8 terminal on Unix. Use Node 22 for the website build. Verify the upgrade alternatives copy individually and that the preview links to available releases.

For a preview, **Prepare Release** creates `preview/vX.Y.Z-preview.N` without
opening a PR to `main`. Review its full SHA and the versioned manifests. Run
**Release** on that branch with `release_tag` set to the preview tag and
`preview_sha` set to the reviewed commit. Leave `release_pr` empty. The workflow
checks branch ownership of the commit before building and again before tagging.
A moved branch, a conflicting tag or a failed stable lookup stops publication.
Confirm the prerelease has exactly 24 assets and that Latest stayed on stable.

For stable, run **Prepare Release** once with the approved version. Review the resulting
`chore: prepare release vX.Y.Z` PR, including `Cargo.lock`, the complete
changelog and the crate and package manifests for all bundled plugins.

The script updates the shared workspace version, all internal dependency
versions, bundled `Cargo.toml` files, bundled `plugin.toml` files, and the
stable changelog section. A preview keeps the unreleased notes in place.
Release validation fails if any of these versions diverge.

## Required verification

Run the following checks before tagging. The channel tests use disposable manifests and mocked GitHub and registry commands.

```bash
bash scripts/test_release_channels.sh
python3 scripts/test_plugin_archives.py
cargo fmt --all -- --check
cargo deny --locked check advisories bans sources
cargo test --locked --workspace --all-targets
cargo test --locked --workspace --doc
cargo test --locked -p lla --features wasm-plugins
cargo clippy --locked -p lla --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo clippy --locked -p lla --no-default-features --all-targets -- -D warnings
```

Dependency failures block CI. Fix the affected dependency and rerun the audit against the same workspace lockfile used for packaging.

CI and release builds run `sh .github/scripts/build_netbsd.sh` inside NetBSD 10.1
on AMD64. It checks the native Rust host, rejects Wasmtime in the default
dependency graph, builds the locked release and exercises help, channel selection,
listings, diagnostics and the source installation fallback before copying the binary.

Linux, macOS and Windows distribution builds enable `wasm-plugins`. On Windows,
both AMD64 and ARM64 runners check the executable and each DLL for the expected
architecture and static MSVC runtime. The native smoke test checks version, JSON,
diagnostics and upgrade help. The installer runs against local fixtures under
PowerShell 7 and also under Windows PowerShell 5.1 on AMD64.

Build the SDK fixtures, including a real Component Model target:

```bash
cargo check --manifest-path sdk/tests/fixtures/minimal_native/Cargo.toml
cargo check --manifest-path sdk/tests/fixtures/custom_batch/Cargo.toml
rustup target add wasm32-wasip2
cargo build --manifest-path sdk/tests/fixtures/wasm_component/Cargo.toml \
  --target wasm32-wasip2
```

### Test the packaged CLI and plugins together

On a supported native host, build the archives and pass the actual CLI path to
the verifier. For example, on Apple Silicon run the following from the repo root.

```bash
cargo build --locked --release -p lla --features wasm-plugins --target aarch64-apple-darwin
./scripts/build_plugins.sh --target aarch64-apple-darwin
./scripts/verify_plugins_v3.sh dist/plugins-macos-arm64 target/aarch64-apple-darwin/release/lla
```

The verifier requires Python 3.11 or newer. It compares the ZIP and, on Unix,
the TAR archive with the staged files, manifests, entrypoints and checksums.
It loads an extracted copy in a temporary profile for the native and WASM tests.
Omit the CLI argument for a local debug build. To check a cross-built archive
without loading foreign libraries, run `python3 scripts/verify_plugin_archives.py dist/plugins-linux-arm64` with the matching package directory.

## Publication order

Merging the reviewed PR labelled `release` into `main` starts stable publication.
The workflow creates the tag at the exact PR merge commit and checks out that
commit for every job. Never push a separate tag. Verify the tag and merge
commit agree and the release asset inventory matches the applicable count above.

Stable releases publish crates in dependency order.

```text
lla_plugin_interface
        ↓
lla_plugin_sdk_macros
        ↓
lla_plugin_sdk
        ↓
lla_plugin_utils
        ↓
lla
```

After each dependency is published, the workflow waits until crates.io exposes
that exact version before continuing. A resumed workflow skips versions already
published and rejects an inconsistent partial publication state.

The GitHub release is published only after validation, binary/plugin artifact
collection (including NetBSD and both Windows architectures) and uploaded asset verification succeed. Stable releases also require completed crates.io publication.

## Resume an interrupted publication

Retry failed jobs first to retain the verified artifacts. For a preview, use the same branch, tag and reviewed SHA. Never move an existing tag. If a
new stable run is needed, dispatch **Release** from `main` with `release_tag` set to
the existing tag and `release_pr` set to the original merged PR number. Keep
the release label on that PR. The workflow checks the merge SHA and rejects
a moved tag, an already published release or a draft whose prerelease flag disagrees with the tag. Existing draft assets must match
the verified checksums, including the checksum manifest itself.

If content differs, stop for review. Never move a published tag or replace a
published crate. To correct a published preview, use a new reviewed preview number. Keep the public installation default on stable. Publish the corresponding website only once the stable release
downloads are available and verified.
