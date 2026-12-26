# Navigation

Use `j` to revisit a folder, `lla --explore` to browse one level at a time and `lla -F` to find files across a tree.

## Directory jumping

Set up shell integration once:

```bash
lla jump --setup
```

The setup detects Bash, Zsh, or Fish and adds a shell function to the relevant
configuration file. Override detection with `lla jump --setup --shell fish`.
Restart the terminal or source the changed shell file, then run `j` to choose a
directory and change into it.

`lla` itself prints the selected path because a child process cannot change its
parent shell's working directory; the generated `j` function performs the
actual `cd`.

### Shell functions with `shell-init`

`lla shell-init` prints `j` and `lcd` for your shell instead of editing your
configuration. `lcd [path]` opens the [fuzzy finder](#fuzzy-view) on folders
and changes into the one you pick. Add one line to your shell configuration:

| Shell | Line |
| --- | --- |
| Bash (`~/.bashrc`) | `eval "$(lla shell-init bash)"` |
| Zsh (`~/.zshrc`) | `eval "$(lla shell-init zsh)"` |
| Fish (`~/.config/fish/config.fish`) | `lla shell-init fish \| source` |
| PowerShell (`$PROFILE`) | `Invoke-Expression (& lla shell-init powershell \| Out-String)` |

### Jump by name

```bash
j api
j "Design drafts"
lla jump api
```

`j api` changes into the matching directory. `lla jump api` prints its path. Matches take the directory name, bookmarks, path, visits and recency into account. A single match goes straight there. For several matches, choose in the picker. Without a terminal, an ambiguous or missing match writes a diagnostic to stderr and leaves the working directory alone. Use `j` on its own for the full picker.

If your old `j` ignores arguments, replace its definition with the `shell-init` line for your shell above and reload the shell. If you already use `shell-init`, reload your shell configuration to pick up the new function. Your bookmarks and history stay in place.

### Bookmarks and history

```bash
lla jump --add ~/projects/my-app
lla jump --remove ~/projects/my-app
lla jump --list
lla jump --clear-history
```

Bookmarks appear before recent directories in the selector. Interactive listings record each directory once and skip paths covered by `exclude_paths`.

Set `LLA_JUMP_DIR` to an absolute directory to keep a separate `jump.json` for bookmarks and history. Unset it to return to your usual history. Switching directories leaves both files in place.

## Explorer

```bash
lla --explore
lla --explore ~/Downloads
```

The bar above the list shows your location and sort order. Type a finder query to narrow the current folder. The starting folder is the upper navigation limit. A folder shown only to reach matching children cannot be marked or modified. Entries inside archive previews are read-only.

| Key | Action |
| --- | --- |
| `F1` | Show keyboard help. Press any key to return. |
| `Enter` | Enter the highlighted folder or finish with the selected paths on a file. |
| `Right` / `Left` | Enter a folder or go to its parent when the filter is empty. |
| `Alt+Left` / `Alt+Right` | Go back or forward in folder history. |
| `Tab` / `Shift+Tab` | Mark entries across folders. |
| `F4` / `Shift+F4` | Cycle through name, size and modification time, or reverse the order. |
| `F5` | Refresh this folder. |
| `Ctrl+O` / `Ctrl+E` / `Ctrl+Y` | Open, edit or copy the selected paths. |
| `F2` | Rename the highlighted entry. Marks follow renamed folders. |
| `F3` | Copy, move, send to system Trash or quarantine. The first choice is Cancel. |
| `Esc` / `Ctrl+C` | Leave without printing a selection. Completed changes remain in place. |

For copy and move, enter a destination folder relative to the current folder or an absolute path. Check each source and destination before confirming. When a name is taken, **Skip** is the default. **Keep both** picks a free name. **Replace** is available for regular files and saves the old file to the managed trash first. Use `lla plugin run trash list` and `lla plugin run trash restore -- ID` to recover it.

Restore system Trash items from your operating system. For managed quarantine, use `lla scan --history` and `lla scan --restore ID`.

## Fuzzy view

```bash
lla --fuzzy
```

<img src="https://github.com/user-attachments/assets/ec946fd2-34d7-40b7-b951-ffd9c4009ad6" className="rounded-2xl" alt="fuzzy" />

Fuzzy view supports interactive search, multi-selection, and file actions.
Matched characters are highlighted, and matches in the file name rank above
matches in its directory.

Start typing as soon as the prompt appears. Files and folders show up as the finder scans. The best match stays at the top. Once you move with the arrow keys, the highlight follows your choice while it stays in the list.

Press `Enter` to pick the highlighted path during the scan. If you type a query and press `Enter` before any result appears, the finder waits for the final ranking. Press `Esc` to cancel.

`Ctrl+F` switches between three modes, shown before the prompt:

| Mode | Lists | Start in it with |
| --- | --- | --- |
| files | Files whose path matches the query. | `lla -F` |
| folders | Folders whose path matches the query. | `lla --dirs` |
| text | Lines inside files that contain the query. | `lla --contents` |

Text mode searches for the query literally, ignoring case unless it contains an
uppercase letter, and needs at least two characters. It skips binary files and
files over 8 MiB, shows results as they are found, and starts over as soon as
the query changes. `Ctrl+E` opens the editor at the matching line for editors
that support it (Vim, Neovim, Nano, Emacs, Helix, VS Code, Cursor, Zed, Sublime
Text and others); `Enter` still prints just the file path.

Terminals at least 120 columns wide show a preview of the highlighted entry:

- source code and config files with syntax highlighting and line numbers; in
  text mode the preview scrolls to the matching line and marks it
- folders as a list of what is inside them
- images (PNG, JPEG, GIF, WebP, BMP) as a picture with their pixel size
- CSV and TSV files as aligned tables
- minified JSON reformatted so it can be read
- the contents of zip, tar and tar.gz archives
- a hex dump and the likely file type for anything binary

Images are drawn at full resolution in terminals that support the Kitty
graphics protocol (Kitty, Ghostty, WezTerm) and with colored half blocks
everywhere else, including Windows Terminal and inside tmux. Set
`LLA_IMAGES=kitty`, `blocks` or `off` to choose yourself.

The finder and its previews use the colors of your current theme.

For large folders, the finder can show cached paths while it checks the folder
again. The fresh list replaces the cached one when the scan finishes. Set
`listers.fuzzy.remember_index = false` to turn this off.

Press `F1` for keyboard help. Text mode starts with up to 20 lines per file and 2,000 overall. Press `F3` to double the limits, up to 320 per file and 32,000 overall. The status line reports skipped binary, unreadable and oversized files.

Use `lla --changed -F` to preview patches and `Ctrl+E` to open an existing file at its first changed line in supported editors. Deleted paths can be reviewed but cannot be opened or selected for file operations.

The finder draws on the terminal and prints selected paths to stdout. For scripts, `--print0` separates paths with a NUL byte so spaces and newlines in names stay intact.

```bash
lla -F --print0 | xargs -0 -n 1 printf '%s\n'
```

The finder checks active filters before showing cached entries. Searches that respect Git ignore files walk the tree afresh.

### Query syntax

| Query | Matches |
| --- | --- |
| `cfg mod` | Paths fuzzy-matching every space-separated term. |
| `'exact` | Paths containing `exact` literally. |
| `^src` / `.rs$` | Paths starting / ending with the text. |
| `!test` | Paths not containing `test`. |

Lowercase terms ignore case; a term containing an uppercase letter is
case-sensitive.

| Key | Action |
| --- | --- |
| `Up` / `Down`, `Ctrl+K` / `Ctrl+J`, `Ctrl+P` / `Ctrl+N` | Move up / down. |
| `Ctrl+U` / `Ctrl+D`, `PageUp` / `PageDown` | Move a page up / down. |
| `Ctrl+G` / `Alt+G` (or `Ctrl+Home` / `Ctrl+End`) | Jump to start / end. |
| `Tab` / `Shift+Tab` | Toggle selection and move down / up. |
| `Ctrl+F` | Switch between files, folders and text inside files. |
| `Ctrl+T` | Toggle the preview pane. |
| `Enter` | Return the highlighted file or selected files. |
| `Ctrl+E` | Open selected files in an editor (at the matching line in text mode). |
| `Ctrl+Y` | Copy selected paths to the clipboard. |
| `Ctrl+O` | Open selected files with the system opener. |
| `F2` | Rename the highlighted file; Enter confirms and Esc cancels. |
| `Ctrl+C` / `Esc` | Exit. |

Search input also supports `Ctrl+W` or `Alt+Backspace` to delete the previous
word, `Ctrl+H` for backspace, `Delete`, `Ctrl+A` or Home to move to the start,
and End to move to the end.

Plain entries in `listers.fuzzy.ignore_patterns` (such as `.git` or `target`)
match whole path components, so `.git` does not hide `.github`. Use a `glob:`
or `regex:` prefix for other matching.

### Choose the editor

The editor is selected in this order:

1. `listers.fuzzy.editor` in the lla config.
2. `$EDITOR`.
3. `$VISUAL`.
4. `nano` on macOS/Linux or `notepad` on Windows.

```toml
[listers.fuzzy]
editor = "nvim"
```

Editor arguments are supported, for example `editor = "code --wait"`.

See [Configuration](configuration.md) for `exclude_paths` and other persistent
defaults.
