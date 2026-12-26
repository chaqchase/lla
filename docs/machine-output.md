# Machine output

`lla` provides stable JSON, NDJSON, and CSV listing modes for scripts and data
pipelines. They preserve normal path, filtering, sorting, depth, and archive
behavior; only rendering changes. JSON and NDJSON include plugin fields, while
listing CSV uses the fixed schema below.

## Formats

```bash
lla --json
lla --json --pretty
lla --ndjson
lla --csv
```

- `--json` streams one JSON array. `--pretty` only affects this mode.
- `--ndjson` emits one JSON object per line.
- `--csv` emits a header followed by data rows.
- The three output flags are mutually exclusive.

## Several roots and exact paths

`lla src docs --json` produces one array. NDJSON emits one record per line and CSV emits one header. Warnings go to stderr. A missing root yields failure while preserving rows from readable roots. `--strict` also fails on unexpected traversal limits or unreadable branches. A requested depth is intentional.

```bash
lla -F --print0 | xargs -0 -n 1 printf '%s\n'
```

`--print0` uses a NUL terminator per existing path, including native path bytes on Unix. It excludes headings, decorations, deleted paths and context-only parents. It cannot be combined with the other output flags or content search.

## Git change records

`lla --changed --json` emits an array. `--ndjson` emits the same objects individually. Changed CSV uses this separate header.

```text
path,previous_path,index,worktree,comparison,exists,metadata
```

`previous_path` is the original repository-relative path for a rename. `index` and `worktree` are Git porcelain status characters. A dot denotes an unchanged side and `?` denotes an untracked path. `comparison` carries the optional status against `--since`. Deleted entries have `exists=false` and null metadata. Existing entries embed a listing record. CSV encodes metadata as JSON. Ordinary `-G` continues to use the listing schema.

## Watch events

`lla --watch --ndjson` sends `initial` rows followed by `resync` with `count` and `complete`. Further frames contain `add`, `change`, `rename` or `remove` rows and a new `resync`. Rows contain `path`, nullable `previous_path` and `entry`. A removal has a null entry. `--changed` uses the change record for the entry. On a fatal error the stream reports `error` with a message and exits unsuccessfully.

## JSON and NDJSON fields

```json
{
  "path": "src/main.rs",
  "name": "main.rs",
  "extension": "rs",
  "file_type": "file",
  "size_bytes": 1234,
  "modified": "2024-05-01T12:34:56Z",
  "created": null,
  "accessed": null,
  "mode_octal": "0644",
  "owner_user": "mohamed",
  "owner_group": "staff",
  "inode": 1234567,
  "hard_links": 1,
  "allocated_size_bytes": 4096,
  "xattrs": {"user.example": 12},
  "has_acl": false,
  "security_context": null,
  "mount_point": "/",
  "mount_source": "/dev/sda1",
  "filesystem": "ext4",
  "symlink_target": null,
  "is_hidden": false,
  "git_status": "M.",
  "plugin": {}
}
```

`extension`, timestamps other than `modified`, ownership, filesystem metadata,
the symlink target, and Git status can be `null`. `file_type` is `file`, `dir`,
`symlink`, or `other`. The `plugin` object contains enabled plugin fields.

## CSV columns

CSV uses this fixed column order:

```text
path,name,extension,file_type,size_bytes,modified,created,accessed,mode_octal,owner_user,owner_group,inode,hard_links,allocated_size_bytes,xattrs,has_acl,security_context,mount_point,mount_source,filesystem,symlink_target,is_hidden,git_status
```

Plugin actions have their own typed output modes. See
[Installing and managing plugins](plugins/README.md#run-an-action).

For selecting records before emission, see
[Filtering and search](filtering-and-search.md).

## Search results

Content search uses a separate output contract:

```bash
lla --search "TODO" --json
lla --search "TODO" --ndjson
lla --search "TODO" --csv
```

For search, both `--json` and `--ndjson` pass through ripgrep's newline-delimited
JSON event stream. It contains ripgrep event types such as `begin`, `match`,
`end`, and `summary`; it is not the listing JSON array described above.
`--pretty` does not transform this event stream.

Search CSV currently prints one line per collected match under these columns:

```text
file,line,column,kind,text
```

The CSV writer quotes commas, double quotes and newlines. Each matched line gives its one-based line number and the first matched byte column. Expect a summary per ripgrep batch in JSON modes.

See [Filtering and search](filtering-and-search.md#search-file-contents) for the
search filters that are currently applied.
