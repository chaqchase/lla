# Project overview and setup checks

Use `lla project` to inspect a codebase and `lla doctor` to check your local
setup. Both commands work without installed plugins or network access.

## Find the nearest project

```bash
lla project
lla project ./packages/api/src
lla project ./packages/api --json
```

Starting at the requested file or directory, lla walks upward to the nearest
Rust, Node.js, Python or Go project. A mixed project has one result for each
ecosystem. Where a workspace manifest is available, the result shows the
workspace path and can pick up a shared lockfile. A plain folder still gets
a size measurement and a Git summary.

| Field | What it means |
| --- | --- |
| Dependencies | Declarations in the local manifest or requirements file. An unreadable or dynamic dependency list can appear as unknown. |
| Lockfiles | Paths found for each ecosystem, with missing or multiple files highlighted for review. A requirements file can contain unpinned versions. |
| Toolchain | The declared version, when present, and the executable found on your current `PATH`. A shim can still need setup. |
| Git | Branch and counts of staged, unstaged, untracked and conflicted changes across the repository. A path can have both staged and unstaged changes. |
| Size | The scanner's measurement of the project, including small files. Build and environment folders are listed separately and nested outputs count once. |

lla reads local declarations without running project scripts, installing
packages or invoking language toolchains. Git status uses the local Git
executable. If coverage is incomplete, check the unreadable count before
comparing totals. Run `lla scan` on the same root for a closer look.

## Diagnose your setup

```bash
lla doctor
lla doctor --json
```

The checks cover the global config, the nearest project profile, listing limits
and exclusion counts, Git, ripgrep, your editor and theme, shell integration,
completion locations, enabled plugins and shortcut actions. Shell checks look
in standard locations. A custom shell setup can work even if lla cannot find
its startup line.

The terminal report starts with a summary, then shows failed checks and
warnings before successful checks. Suggested repairs appear below the
affected item. The report uses your selected theme and adapts to the
terminal width. Run `lla --no-color doctor` for a plain copy.

A **warning** identifies an unavailable optional feature or a setup that needs
review. A **failure** means a configured feature could not be used or validated.
Each warning and failure suggests a repair. For example, if a project profile
fails to parse, fix the reported file and run `lla doctor` again. The global
settings remain available while the profile is invalid.

The JSON output contains a `checks` array. Use each check's stable `id` and
`state` (`pass`, `warning`, `failure`) for automation. The `feature`, `detail`
and optional `repair` fields explain the result.

```bash
lla doctor --json | jq '.checks[] | select(.state == "failure")'
```

Diagnostics read local configuration and plugin metadata. They leave settings,
history and shell files unchanged and never load plugin code. Raw configuration
lines and editor arguments are omitted. Check local paths and plugin names
before sharing a report.
