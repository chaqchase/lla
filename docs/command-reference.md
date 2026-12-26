# Command reference

This page is a compact map of the public CLI. `lla --help` and
`lla <subcommand> --help` are authoritative for the installed version.

```text
lla [OPTIONS] [path]... [SUBCOMMAND]
```

The path defaults to `.` and may also be a supported archive or one file.
With several paths in a human view, each directory is listed under a `path:` header like
`ls`; a path that cannot be listed is reported and the rest are still listed,
with exit status 1. If a path has the same name as a subcommand (for example
a `config` directory), run `lla ./config` to list it.

[Generated help](generated-reference.md) includes every subcommand and typed plugin field. For colliding shortcuts use `--builtin`. Use `./project` or `./doctor` for literal paths.

## New selections and workflows

| Option | Effect |
| --- | --- |
| `--changed`, `--since REF` | Review staged, unstaged and untracked paths or compare with a commit. |
| `--watch` | Follow a single root. Use `--ndjson` to pipe events. |
| `--explore` | Navigate, preview, mark and act on files. |
| `--where EXPR` | Require a typed field comparison. Repeat for AND. |
| `--strict` | Return failure for an unexpectedly incomplete traversal. |
| `--print0` | Emit raw paths with NUL separators, including picked paths. |

## Views

| Option | Short | Purpose |
| --- | --- | --- |
| `--long` | `-l` | Detailed metadata. |
| `--tree` | `-t` | Hierarchical tree. |
| `--table` | `-T` | Column-oriented table. |
| `--grid` | `-g` | Terminal-width grid. |
| `--grid-ignore` | | Ignore terminal width in grid view. |
| `--sizemap` | `-S` | Visual size map. |
| `--timeline` | | Group entries by time period. |
| `--git` | `-G` | Git status and repository information. |
| `--fuzzy` | `-F` | Interactive fuzzy finder. |
| `--recursive` | `-R` | Recursive listing. |
| `--depth <n>` | `-d` | Tree or recursive depth. |

See [Views and display](views.md) for screenshots and examples.

## Sorting and selection

| Option | Short | Purpose |
| --- | --- | --- |
| `--sort name\|size\|date` | `-s` | Select the sort key. |
| `--sort-reverse` | `-r` | Reverse ordering. |
| `--sort-dirs-first` | | Put directories first, also when reversed. |
| `--sort-case-sensitive` | | Use case-sensitive sorting. |
| `--sort-natural` | | Sort embedded numbers naturally. |
| `--no-sort-dirs-first`, `--no-sort-case-sensitive`, `--no-sort-natural` | | Turn off a sort setting enabled in config. |
| `--filter <pattern>` | `-f` | Filter names or extensions. |
| `--preset <name>` | | Apply a configured preset; repeatable. |
| `--size <range>` | | Filter by file size. |
| `--modified <range>` | | Filter by modification time. |
| `--created <range>` | | Filter by creation time. |
| `--case-sensitive` | `-c` | Use case-sensitive filtering. |
| `--ignore-case` | | Turn off `filter.case_sensitive` from config. |
| `--refine <pattern>` | | Apply sequential name/path refinements; repeatable. |
| `--respect-gitignore` | | Apply Git ignore rules. |
| `--no-gitignore` | | Override configured Git-ignore behavior. |

## Entry types and symlinks

| Option | Purpose |
| --- | --- |
| `--dirs-only`, `--files-only`, `--symlinks-only` | Show only one entry type. |
| `--no-dirs`, `--no-files`, `--no-symlinks` | Hide one entry type. |
| `--show-symlinks` | Include links whose targets match file/directory-only filters. |
| `--dereference` (`-X`) | Use symlink-target metadata. |
| `--no-symlink-target` | Hide the rendered target suffix. |
| `--all` (`-a`) | Show dotfiles. |
| `--almost-all` (`-A`) | Show dotfiles except `.` and `..`. |
| `--no-dotfiles` | Hide dotfiles. |
| `--dotfiles-only` | Show only dotfiles. |

See [Filtering and search](filtering-and-search.md) for pattern and range syntax.

## Metadata and presentation

| Option | Short | Purpose |
| --- | --- | --- |
| `--icons`, `--no-icons` | | Override icon display. |
| `--hyperlink [always\|auto\|never]` | | Control OSC 8 links. |
| `--color auto\|always\|never` | | Use automatic color detection (default), force ANSI colors even in pipes, or disable colors. |
| `--no-color` | | Same as `--color never`. |
| `--include-dirs` | | Calculate recursive directory sizes. |
| `--permission-format <format>` | | Choose symbolic, octal, binary, verbose, or compact. |
| `--hide-group` | | Hide the long-view group column. |
| `--relative-dates` | | Use relative long-view timestamps. |
| `--show-group`, `--absolute-dates` | | Turn off `hide_group` / `relative_dates` from config. |
| `--date-format <format>` | | Set the strftime date format. |
| `--inode` | `-i` | Show inode numbers. |
| `--links` | `-H` | Show hard-link counts. |
| `--allocated-size` | | Show allocated bytes. |
| `--extended` | `-@` | Show extended attributes. |
| `--context` | `-Z` | Show ACL or SELinux context. |
| `--mounts` | `-M` | Show mount information. |

## Search and machine output

| Option | Purpose |
| --- | --- |
| `--search <pattern>` | Search file contents with ripgrep. |
| `--search-context <n>` | Set surrounding context lines. |
| `--search-pipe <plugin:action[:arg...]>` | Send matching paths to a plugin; repeatable. |
| `--json` | Emit one JSON array. |
| `--ndjson` | Emit one object per line. |
| `--csv` | Emit a CSV header and rows. |
| `--pretty` | Pretty-print `--json`. |

See [Machine output](machine-output.md) for schemas.

## Plugin overrides

| Option | Purpose |
| --- | --- |
| `--enable-plugin <name>` | Enable a plugin for the invocation; repeatable. |
| `--disable-plugin <name>` | Disable a plugin for the invocation; repeatable. |
| `--plugins-dir <path>` | Override the writable plugin directory. |

## Subcommands

| Command | Purpose | Detailed guide |
| --- | --- | --- |
| `clean` | Remove invalid plugins. | [Plugins](plugins/README.md) |
| `completion` | Generate shell completion scripts. | [Configuration](configuration.md#shell-completion) |
| `config` | View or modify configuration. | [Configuration](configuration.md) |
| `project`, `doctor` | Inspect a project or installation. | [Diagnostics](project-and-doctor.md) |
| `snapshot` | Save or compare an inventory. | [Snapshots](workflows.md#compare-folders-without-git) |
| `diff` | Compare paths or a path against Git. | [Views](views.md#compare-files-and-directories) |
| `init` | Create configuration interactively or from defaults. | [Getting started](getting-started.md#initialize-lla) |
| `install` | Install prebuilt, Git, or local plugins. | [Plugins](plugins/README.md#install-plugins) |
| `jump` | Manage bookmarks/history and select a directory. | [Navigation](navigation.md#directory-jumping) |
| `shell-init` | Print the `j` and `lcd` shell functions for bash, zsh, fish or PowerShell. | [Navigation](navigation.md#shell-functions-with-shell-init) |
| `list-plugins` | List discovered plugins. | [Plugins](plugins/README.md#inspect-an-installation) |
| `plugin` | Run actions or inspect, validate, and migrate packages. | [Plugins](plugins/README.md) |
| `scan` | Show what fills the disk and clean it up (`--report`, `--json`, `--top N`). | [Disk scan](disk-scan.md) |
| `shortcut` | Manage plugin-action shortcuts. | [Configuration](configuration.md#shortcuts) |
| `theme` | Manage, install, and preview themes. | [Configuration](configuration.md#themes) |
| `update` | Update all plugins or a named plugin. | [Plugins](plugins/README.md) |
| `upgrade` | Upgrade the lla executable. | [Getting started](getting-started.md#upgrade) |
| `use` | Open the interactive plugin manager. | [Plugins](plugins/README.md) |

## General options

| Option | Short | Purpose |
| --- | --- | --- |
| `--help` | `-h` | Print help. |
| `--version` | `-V` | Print the version. |
| `--license` | | Print the embedded MIT license. |
