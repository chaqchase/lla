# GitHub Workflows Overview

This repository uses regular CI for pull requests and a short two-action release process:

1. Prepare a stable PR or an isolated preview branch.
2. After approval, merge the stable PR or dispatch Release on the preview branch with the reviewed SHA.

The canonical maintainer checklist is in
[`docs/maintainers/releasing.md`](../../docs/maintainers/releasing.md).

## CI (`ci.yml`)

- Triggered on pushes and pull requests to `main` when Rust sources, manifests, proto files, scripts, workflow files, package metadata, or toolchain files change.
- Runs formatting, Clippy, tests, and release-mode build checks across Linux,
  macOS, Windows AMD64, and Windows ARM64.
- Builds the default-feature CLI natively on NetBSD, verifies that Wasmtime is
  absent from its dependency graph, smoke-tests it, and uploads
  `lla-netbsd-amd64`.
- Builds GNU/Linux artifacts against an explicit glibc 2.28 baseline and rejects newer symbol requirements.
- Uses the [same package script](../scripts/package_linux.sh) as Release to build all 12 Linux packages for stable versions. Preview builds skip that step. Debian and Alpine containers install the local packages and verify the binary checksum, version and JSON output on amd64, arm64 and 32-bit x86.
- CI and Release run Clippy, tests and offline fixtures for both channels. Stable releases also require crate publication dry runs.

## Prepare Release (`prepare-release.yml`)

- Started manually from **Run workflow**.
- Inputs:
  - `version` accepts stable `X.Y.Z` or preview `X.Y.Z-preview.N` with an optional `v` prefix. Use a positive preview number and no leading zeroes.
  - `changelog`: optional fallback markdown if `CHANGELOG.md` has no `## [Unreleased]` section.
- Opens a stable PR or prepares `preview/vX.Y.Z-preview.N` without touching `main`.
- Updates:
  - root workspace version in `Cargo.toml`
  - explicit internal dependency versions across `lla`, `lla_plugin_sdk`,
    `lla_plugin_sdk_macros`, and `lla_plugin_utils`
  - every `plugins/*/Cargo.toml` package version
  - `Cargo.lock`
  - Stable releases promote `## [Unreleased]` to a dated changelog section. Previews read that same section at the tag and retain it for the eventual stable release.

## Release (`release.yml`)

- Stable publication starts when a release-prep PR with the `release` label is merged into `main`.
- A preview requires a manual run from its dedicated branch with `release_tag` and `preview_sha`. Leave `release_pr` empty.
- Every job uses the reviewed commit. Preview tagging waits for all checks and verified assets. A tag push never triggers another release.
- A recovery dispatch on `main` needs the existing `release_tag` and the
  original merged `release_pr` number. The workflow rejects mismatched tags
  and previously published releases.
- Validates before doing release work:
  - tag is `vX.Y.Z` or `vX.Y.Z-preview.N`
  - the stable merge is on `main` or the preview branch points to the reviewed commit
  - tag version matches the workspace, internal dependency, and plugin versions
  - `CHANGELOG.md` includes the required notes
  - stable releases have consistent crates.io state
  - the version is still current and any draft matches its channel
- Runs release gates:
  - `cargo fmt --all -- --check`
  - default, no-default-feature, and all-feature Clippy configurations
  - `cargo test --workspace --all-targets`
  - `cargo test --workspace --doc`
  - `cargo test -p lla --features wasm-plugins`
- Builds and verifies all release assets before publishing:
  - full-featured CLI binaries built with `wasm-plugins`:
    `lla-linux-{amd64,arm64,i686}`, `lla-macos-*`, and
    `lla-windows-{amd64,arm64}.exe`
  - full-featured static musl binaries with Wasmtime: `lla-linux-{amd64,arm64}-musl`
  - native `lla-netbsd-amd64`, built and smoke-tested inside NetBSD 10.1 with
    default features and no Wasmtime dependency
  - Windows AMD64/ARM64 plugin `.zip` archives, built and verified on native
    GitHub-hosted runners
  - plugin archive checks compare ZIP and Unix TAR files with the staged packages. Native runners exercise the extracted plugins with the matching release CLI.
  - Stable versions also include `.deb`, `.rpm`, `.apk` and `.pkg.tar.zst` packages.
  - `themes.zip`
  - final `SHA256SUMS`
- GNU/Linux CLI and plugin artifacts are built with pinned Zig tooling and must not require glibc newer than 2.28.
- Musl binaries must have no ELF interpreter or dynamic dependencies and pass smoke tests in amd64, arm64 and x86 Alpine containers.
- Install and run each APK in a clean Alpine container. The i686 musl binary ships only inside the x86 APK. The standalone i686 download targets GNU/Linux.
- A preview publishes 24 GitHub assets as a prerelease with `--latest=false`. It skips crates.io and Linux packages. A stable release publishes 36 assets and updates Latest.
- Stable versions publish crates.io packages in dependency order.
  - `lla_plugin_interface`
  - `lla_plugin_sdk_macros`
  - `lla_plugin_sdk`
  - `lla_plugin_utils`
  - `lla`
- Runs `cargo publish --dry-run` immediately before each crate publish; dependent crates are dry-run only after their internal dependencies are visible on crates.io.
- Creates or updates the GitHub release as a draft, uploads verified assets, verifies uploaded assets, then publishes the release.

## Stable Release Checklist

1. Add release notes under `## [Unreleased]` in `CHANGELOG.md`.
2. Run **Prepare Release** with the target version.
3. Review and merge the generated `chore: prepare release vX.Y.Z` PR.
4. Watch the **Release** workflow; it creates the matching tag automatically.
5. Retry failed jobs first. A manual recovery requires the same tag and merged PR number. Existing crates are skipped and draft assets must match the verified checksums.

## Required Secrets

- `GITHUB_TOKEN`: provided by GitHub Actions.
- `CRATES_IO_TOKEN`: required for publishing the interface, SDK macro, SDK,
  utilities, and CLI crates for stable releases only.

## Helper Scripts

- `scripts/test_release_channels.sh` checks both channels using offline fixtures.
- `.github/scripts/release_inventory.py` guards against published versions, stale previews and channel mismatches during recovery.

- `.github/scripts/prepare_release.sh` updates release versions and changelog content for the generated PR.
- `.github/scripts/release_helpers.sh` contains shared validation, expected asset, checksum, crates.io, and GitHub release helpers.
- `scripts/build_plugins.sh` builds plugin dynamic libraries and produces
  `.tar.gz` plus `.zip` archives on Unix and `.zip` archives on Windows.
- `.github/scripts/check_glibc_baseline.sh` enforces the documented GNU/Linux compatibility baseline.
- `.github/scripts/smoke_test_musl.sh` exercises core features and the explicit plugin error inside Alpine.
