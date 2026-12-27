# Review changes and compare folders

## Start with a Git change

In a repository, select modified, staged, deleted, renamed and untracked paths. The root limits the results. A directory shown solely to connect a tree never becomes a selected file.

```bash
lla --changed -t
lla --changed -F
lla --changed --search TODO -f .rs
lla --changed --since HEAD --json
```

The picker previews the staged patch and the working tree patch. Edit jumps to a changed line where the editor supports it. Deleted paths remain visible for review. You cannot open or edit them. Use `--since main` to compare the working tree directly to the named commit and include untracked files. This can include paths already committed on your branch. A missing reference or unavailable repository produces an error. Use `-G` to see the usual listing with Git status, including unchanged entries.

## Follow a directory

```bash
lla src --watch -t -f '.rs OR .toml'
lla --watch -G
lla --changed --watch --ndjson
```

Up and Down scroll. Press q, Escape or Ctrl+C to quit. In a pipeline, use `--ndjson`. The stream identifies initial entries, additions, edits, renames and removals. An event describes the selected view. Removing a path from the view can mean it stopped matching a filter. A rename can appear as a removal and an addition when file identity is unavailable.

The watcher coalesces rapid saves, periodically reconciles the selection and polls if notifications fail. Set `LLA_WATCH_POLL=1` to force polling. Watch accepts one root. It cannot drive the picker, explorer, content search, JSON arrays, CSV, NUL output or action pipelines. Refreshing the view does not run file actions.

## Compare folders without Git

```bash
lla diff src backup
lla diff src backup --exact
lla snapshot save src --output before.json --hash
lla snapshot diff before.json src --json
lla snapshot save src --output after.json --hash
lla snapshot diff before.json after.json
```

A directory diff checks paths and sizes by default. Exact mode reads equal-sized files in chunks. `lla diff src --git` compares with the Git reference and includes same-size edits. File-to-file comparison still produces text hunks or a binary summary.

A snapshot records relative paths, types, sizes, modification times and link targets, skips Git internals and never follows links into their targets. The save command refuses to overwrite a file and excludes its own destination. Store multiple inventories outside the directory being measured. By default, matching metadata leaves contents unverified. With `--hash`, hashes also detect equal-size edits with unchanged timestamps. Comparing two files checks hashes only when both include them.

A snapshot contains no restorable file data. A partial result names inaccessible paths and exits unsuccessfully. Missing data in an incomplete inventory is unknown. Recreate corrupt inventories from accessible files. Use `lla scan . --save usage.json` for allocated-space comparisons. Its baseline and the snapshot inventory have different schemas.

## Choose a safe action

```bash
lla --explore .
lla scan . --report
lla scan . --quarantine
lla scan --history
```

Review the proposed paths and safety reasons before confirming an operation. Skip is the collision default. Keep both creates a new name. Replace requires an explicit choice. Inspect every item in a cleanup confirmation, including any permanent deletions. System Trash is the default and may still use disk space. Restore managed payloads with `lla scan --restore ID`. Use your desktop Trash for system items. Permanent deletions have no recovery payload.

## Find a provider

```bash
lla plugin search risk
lla plugin fields
lla --enable-plugin change_risk --where 'change_risk_score >= 70' --sort change_risk_score -r
lla --enable-plugin reclaimable_space --where 'reclaimable_bytes > 1GiB'
```

Install a missing provider explicitly, for example `lla install --prebuilt change_risk`. Check declared permissions before enabling it. Native code runs with your privileges. Repeat `--where` to require all conditions. Qualify collisions as `plugin.field`. Values with no measured data sort last in either direction.
