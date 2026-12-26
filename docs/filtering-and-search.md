# Filtering and search

Use filters to select directory entries before formatting them. Use content
search to find matching text inside files. Selection happens before presentation.

## Sort entries

```bash
lla --sort name
lla --sort size --sort-reverse
lla --sort date --sort-dirs-first
lla --sort-natural
lla --sort-case-sensitive
```

`--sort` accepts `name`, `size`, `date` or a sortable field shown by `lla plugin fields`. Natural sorting orders numbered names
such as `2.txt` before `10.txt`.

## Filter names and extensions

```bash
lla --filter "test"
lla --filter ".rs"
lla --filter "regex:^test.*\.rs$"
lla --filter "glob:*.{rs,toml}"
```

Name filters are case-insensitive unless `--case-sensitive` is set. Supported
compositions include:

| Form | Meaning |
| --- | --- |
| `test,spec` | Match `test` or `spec`. |
| `+test,api` | Match both `test` and `api`. |
| `test AND .rs` | Logical AND. |
| `test OR spec` | Logical OR. |
| `NOT test` | Logical NOT. |

## Filter by size or time

```bash
lla --size ">10M"
lla --size "512K..2G"
lla --size "..100K"
lla --modified "<7d"
lla --created "2023-01-01..2023-12-31"
```

Size filters accept human-readable units and open or closed ranges. Modified and
created filters accept relative durations and ISO date ranges.

## Filter by entry type and visibility

| Show only | Hide |
| --- | --- |
| `--dirs-only` | `--no-dirs` |
| `--files-only` | `--no-files` |
| `--symlinks-only` | `--no-symlinks` |
| `--dotfiles-only` | `--no-dotfiles` |

`--show-symlinks` includes symlinks whose targets match `--dirs-only` or
`--files-only`. `--all` shows dotfiles; `--almost-all` shows dotfiles except `.`
and `..`.

```bash
lla --dirs-only --dotfiles-only
lla --files-only --no-dotfiles
lla --files-only --show-symlinks
```

## Respect `.gitignore`

```bash
lla --respect-gitignore
lla --no-gitignore
```

The first option applies repository `.gitignore` and Git exclude rules. The
second overrides an enabled configuration default for one run.

```toml
[filter]
respect_gitignore = true
```

## Presets and refinements

Define a reusable preset in `~/.config/lla/config.toml`:

```toml
[filter.presets.rust_sources]
description = "Rust source files changed in the last week"
filter = ".rs"
modified = ">7d"
```

Apply it with `lla --preset rust_sources`. Repeat `--refine <filter>` to apply
additional filters before display and plugin decoration. Every refinement must match. Refinements always
apply to a fresh walk of the filesystem; no listing is cached between runs.

## Search file contents

```bash
lla --search "TODO"
lla --search "TODO" --search-context 5
lla --search "regex:^func.*\("
lla --search "Error" --filter ".rs" --case-sensitive
lla --search "FIXME" --json
```

Content search uses literal matching by default. Prefix the pattern with
`regex:` to enable regular expressions. Human output includes file paths, line
numbers, themed syntax highlighting, context, and match indicators.

Search applies the same name, type, size, time, preset, exclusion, refinement and depth rules to relative and absolute roots. It respects Git ignore files by default. Use `--no-gitignore` to include ignored paths. The walker skips Git internals. Directory-only selection produces no matches. Use `--changed` to search the Git selection.

```bash
lla src --search TODO -f '.rs OR .toml'
lla src --search '-TODO' --no-gitignore --modified '>7d'
```

Matching uses bounded batches. An empty selection searches no files. A missing `rg` executable, invalid pattern or read error produces a diagnostic. A partial or failed search suppresses automatic actions. The action receives each matching path once.

Search supports JSON, NDJSON, and CSV, but their search-specific records differ
from listing records. See [Search results](machine-output.md#search-results).

## Send search matches to a plugin

```bash
lla --search "TODO" --search-pipe file_tagger:list-tags
lla --search "TODO" --search-pipe file_organizer:organize:type
```

The syntax is `plugin:action[:arg...]`. Matching file paths are appended to the
plugin action arguments. See [Plugins](plugins/README.md) for installation,
permissions, and typed actions.
