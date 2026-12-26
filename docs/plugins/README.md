# Plugins

For the complete system design and end-to-end authoring tutorial, read the
[lla architecture and Plugin Platform handbook](../handbook.md). This page is a
concise user guide.

Plugin Platform v3 packages are self-contained directories containing a
schema-3 manifest, a native dynamic library or WebAssembly component, and a
SHA-256 inventory.

```text
my-plugin/
├── plugin.toml
├── libmy_plugin.so        # .dylib on macOS, .dll on Windows
├── checksums.toml
└── README.md              # optional
```

For a WebAssembly package, the native library is replaced by the `.wasm`
component named by `plugin.entrypoint`. Loading it requires an lla host built
with `--features wasm-plugins`. Official x86_64 and ARM64 binaries for Linux,
macOS and Windows include that runtime. NetBSD and 32-bit Linux omit it.
Static musl builds cannot load native shared libraries.

## Install plugins

Search the offline catalog for a name, purpose, action or field. Check the
runtime and permission declarations before choosing a package.

```bash
lla plugin search hash
lla install --prebuilt file_hash
lla install --prebuilt change_risk activity_history
lla install --prebuilt                 # interactive selection
lla install --prebuilt --all           # explicitly select the entire bundle
```

Windows AMD64 and ARM64 each have a matching `.zip` bundle of native DLLs.
NetBSD has no prebuilt bundle. Use one of the source installation commands
below on that platform. Preview builds request the bundle from their exact tag.

For unattended installation, name the plugins or pass `--all`. Redirected
input or output never selects the entire bundle. New WebAssembly permissions
still need interactive approval. Only build source code you trust.

```bash
lla install --git https://github.com/chaqchase/lla file_hash
lla install --dir ./plugins/code_complexity code_complexity
```

Source installs build the entrypoint and create the checksum inventory. A
prebuilt package must already contain a complete `checksums.toml`; installation
fails if any covered file has changed.

## Inspect an installation

```bash
lla plugin info file_hash
lla plugin permissions file_hash
lla plugin doctor
```

`info` and `permissions` verify package checksums and read the manifest without
loading the plugin. `plugin doctor` executes plugin code. It compares the packaged and compiled manifests, checks registered
handlers and output schemas, validates checksums, and exercises the plugin
contract without using the normal plugin data directory.

## Try a plugin and query its fields

`--enable-plugin`, `--disable-plugin`, shortcuts and actions affect only the
current invocation. Use `lla use` to save a selection, or edit `enabled_plugins`
in the appropriate configuration.

```bash
lla plugin fields
lla --enable-plugin change_risk --where 'change_risk_score >= 70' --sort change_risk_score -r
lla --enable-plugin activity_history --where 'activity_last_commit >= 2025-01-01'
lla --enable-plugin reclaimable_space --where 'reclaimable_bytes > 1GiB'
lla --enable-plugin code_complexity --where 'cyclomatic_complexity > 5' --where 'cyclomatic_complexity <= 20' --sort cyclomatic_complexity
```

Use `=`, `==`, `!=`, `<`, `<=`, `>` or `>=`. All conditions must match.
The plugin declares which fields support filtering and sorting. Use
`change_risk.change_risk_score` to disambiguate a name. Byte quantities and
timestamps compare numerically. Missing values fail conditions and sort last
in either direction. Ties use path order. Changing views keeps the same
matches, and ordinary CSV columns stay fixed.

## Update and remove

```bash
lla update file_hash
lla plugin remove file_hash
```

Updates use the recorded source, including prebuilt releases. Packages are
verified before replacement. Failed changes roll back, and the next plugin
load or installation recovers an interrupted transaction. Removal deletes
the managed package files and grants. Settings and user data remain. Check
any reported shortcuts, aliases and enabled entries before the next run.

## Run an action

```bash
lla plugin run <plugin> <action> -- <arguments>
lla plugin run <plugin> <action> --output json -- <arguments>
```

Supported output formats are `human`, `json`, `ndjson`, and `csv`. The older
`lla plugin <plugin> <action>` form is deprecated.

Interactive actions require a terminal and cannot be requested with a machine
output format.

## Permissions

Native plugins are trusted code. Their permissions are declarations presented
to the user but are not an operating-system sandbox.

WebAssembly plugins are default-denied. Approved grants are persisted in
`plugin-grants.toml`, and an update that requests broader access prompts again.
WebAssembly packages can receive scoped filesystem preopens, exact-domain WASI
HTTP access, and gated clipboard or URL-opening host calls. Raw sockets and
subprocess execution are unavailable.

See the [catalog](catalog.md) for bundled plugins, the [development guide](developing.md)
to create one, or the [migration guide](migration-v3.md) when upgrading from an
older lla release.
