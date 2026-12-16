# Plan: lazyfile, a keyboard-driven file manager TUI

Goal: a single-panel file manager in the terminal that is faster to use than Total
Commander / Double Commander and much easier to pick up than yazi. Same look, patterns
and layout as [lazyissue](https://github.com/pixtur/lazyissue): three panels, a footer
with key hints, Catppuccin Mocha, optimistic actions, undo always one key away.

Written 2026-12-12 from the user's first idea notes.

## Layout

```
┌ Path ──────────┐┌ ~/dev/lazyfile ─────────────── filter: "car" ┐┌ Preview ──────────┐
│ /              ││ 📁 agentic/                     3 ·  2h ago  ││  image / text /   │
│ home           ││ 📁 src/                    ~1.2M ·   4m ago  ││  pdf / video      │
│ pixtur •       ││ 🦀 Cargo.toml                612 ·  10:31    ││                   │
│  ⋯ 12 more     ││ 📄 README.md (faded)        2.1K · 2024-03   ││  EXIF / size /    │
│ dev            ││                                              ││  file count /     │
│▌lazyfile       ││                                              ││  selection list   │
│                ││                                              ││                   │
│ Spaces ─────── ││                                              ││                   │
│ [1] ~/Pictures ││                                              ││                   │
│ [2] ~/dev/tixl ││                                              ││                   │
└────────────────┘└───────────────────────── 3 selected in 2 dirs┘└───────────────────┘
 spc select  M move here  C copy here  R rename  U undo  / search  ? help
```

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Stack | Rust, ratatui + crossterm, same theme module and footer/popup patterns as lazyissue | Same feeling; code can be borrowed |
| Keys: typing | Plain letters, digits and `.-_` go into the **quick filter** (Total Commander style). Non-matching rows stay visible at ~20 % brightness; the cursor jumps only between matches | The most frequent action costs nothing |
| Keys: commands | Commands are **Shift+letter** (and a few Ctrl keys). The filter is case-insensitive, so uppercase is free | User's idea; avoids a vim-style mode |
| Keys: navigation | `↑↓ PgUp PgDn Home End`, `Enter`/`→` open, `←`/`Backspace` go up (Backspace first deletes filter text), `Esc` clears filter, then selection | |
| Selection | `Space` / `Insert` toggle (Space is not a filter character), `Shift+↑↓` extend, `Shift+A` all visible, mouse click / ctrl-click | Total Commander habits |
| Selection scope | **Kept across folders**: a set of absolute paths. Folders holding selected items get a yellow dot; the selection panel (bottom left) lists them with counts; footer shows "N selected in M dirs"; frame turns yellow while anything is selected; `Esc` clears | A single panel needs this: select here, walk elsewhere, `Shift+M` |
| Move / copy | `Shift+M` moves the selection into the current folder, `Shift+C` copies; `Ctrl+Shift+1…9` (or `Alt+Shift+1…9`) moves the selection straight into space N | Replaces the second panel of a commander |
| Undo | `Shift+U` undoes, `Shift+Y`/`Ctrl+R` redo. Every operation is journaled (`~/.local/state/lazyfile/journal`) **before** it runs, and the journal survives restarts. Undo checks that the target is unchanged (size + mtime) and refuses otherwise | The user called this important; file ops are the riskiest thing the tool does |
| Delete | Only to the system trash (`trash` crate: freedesktop / Windows recycle bin / macOS). Undo restores from trash. Permanent delete is a separate, confirmed action, not undoable | Makes delete safe to undo |
| Conflicts | Name clashes ask once per batch: skip / overwrite (old file to trash) / keep both (`name (2).ext`) | |
| Long operations | Copies and moves run in a worker; the list updates optimistically with a progress mark; cross-filesystem moves are copy + verify + trash | UI never blocks |
| Dates | < 10 min relative (`3m ago`), today `HH:MM`, this year `12 Mar`, older `2024-03`. Brightness falls with log(age): 100 % today → ~30 % at ≥ 2 years | User's idea; a log scale matches how relevance decays |
| Folder sizes | Background scanner, see [Folder sizes](#folder-sizes). Uncertain values are prefixed `~` | |
| Live updates | Filesystem watcher (`notify`) on the shown folder; new or changing files flash briefly (same animation code as lazyissue) | |
| Recursive search | `/` searches below the current folder by name (fuzzy, `nucleo` matcher), results stream in as relative paths; `Enter` jumps to the file's folder with it focused. `Tab` adds a "containing" field: a built-in content search (regex crate, all cores) over the files the name query matches | Built in rather than ripgrep: no tool needed, and the file set is already known |
| Rename | `Shift+R`. One item: inline edit, stem selected without extension. Several: Figma-style dialog: *Match* (optional, plain or regex), *Rename to* with tokens `[name]`, `[n]` ascending, `[N]` descending, *start from*, padding; live preview of every new name; clash check before running. Tokens are inserted with buttons, so their spelling hardly matters (user, 2026-12-12) | Matches the screenshot the user liked |
| Rename in editor | `Ctrl+E` inside the rename dialog: open the names in `$EDITOR`, vidir-style | Power users expect it; cheap |
| Clipboard | `Shift+P`: copy paths of the selection (newline-separated). `Ctrl+C`: copy the files themselves (`text/uri-list` / `CF_HDROP`) so they paste into Figma, Claude, Finder, … | Covers most "drag into another app" use cases |
| Drag and drop | Terminals can't start a drag. Optional helper: if `ripdrag` or `dragon-drop` is installed, `Shift+D` opens a small drag window with the selection. Windows: a WinForms window from PowerShell (built in, no install) | Real DnD without a GUI dependency in lazyfile |
| Path panel | Removed: the list title shows the path (space keycap, name, folders) | Not useful enough on the side; the user asked to remove it |
| Selection panel | Bottom left, only while something is selected: folders with counts, total size; click to go there | Frees the preview for the focused file; also visible without the preview panel |
| Spaces (was: worklist) | Above the path: folders created, moved/copied into, or added with `W`. Max 9, keycap on the right. Like tabs: each remembers where you were inside it; the space containing the shown folder is active and roots the path. `Tab` opens a picker: digit goes, `m`/`c`+digit moves/copies, `p` pins, `x` removes. `Shift+1…9` goes there; `Ctrl+Shift+1…9` / `Alt+Shift+1…9` moves straight there (quick move was used less than switching). No key overwrites a slot | Konsole eats Alt+digit; digits are filter keys; the user overwrote slots by accident with Ctrl+digit. Spaces change only "by using them" |
| Holding Shift | Highlights the space keycaps, **only where the terminal reports bare modifier presses** (kitty keyboard protocol with "report all keys"); otherwise the keycaps are always shown | Most terminals can't report a held Shift |
| Preview | Text with syntax highlighting (`syntect`), images through `ratatui-image` (kitty / sixel / iTerm2, halfblocks fallback), PDFs via `pdftoppm` (first page), videos via `ffmpeg` (one frame) + `ffprobe` (duration, codec), EXIF via `kamadak-exif`, folders: size, file count, contents | External tools are optional; missing ones only reduce the preview |
| Icons | Nerd Font icons by default (like lazyissue), emoji or plain ASCII as config options | Not every terminal font has Nerd Font glyphs |
| Config | `~/.config/lazyfile/config.toml`: icons, colors, keys, spaces, size scanner limits. Every setting has a default | |
| Platforms | Linux first, then macOS and Windows with the same release workflow as lazyissue | |

## Folder sizes

The "super cool" feature, and the one with the most traps.

- **Model.** For every directory the cache stores: its own mtime, the sum of its direct
  files, the list of child directories, and the summed total. A total is the own sum
  plus the children's totals.
- **Freshness.** A directory's mtime changes when entries are added, removed or renamed
  directly in it, but **not** when a file inside grows. So a cached total is shown as
  `~1.2G` (estimated) until it has been confirmed in this session, and plain `1.2G` once
  the scan is done and the watcher has seen no change since.
- **Scheduling.** A worker pool scans breadth-first: visible folders of the current
  directory first, then their children, cancelled and reprioritized when you navigate.
  Rescans only `stat` directories; they list a directory again only when its mtime changed.
- **Limits.** Don't cross filesystem boundaries; skip network mounts (`/proc/mounts` type:
  nfs, cifs, sshfs, fuse.*) and pseudo filesystems unless enabled; count hard links once;
  never follow symlinks; low I/O priority (`ioprio`) on Linux.
- **Cache.** One file per filesystem root in `~/.cache/lazyfile/sizes/`, written in
  the background, compact binary (e.g. `bincode`). Unknown sizes show `…` while scanning.
- **Sorting by size** uses estimated values and resorts quietly as numbers arrive
  (focus stays on the same file).

## Stages

- [x] 0. Skeleton: theme, three-panel layout, footer, help popup, event loop,
      README/CHANGELOG, release workflow copied from lazyissue.
- [x] 1. Browsing: list (folders first, icons, size, faded dates), navigation, path panel
      with "N more", mouse, hidden files toggle, sorting (`Shift+S`, `Shift+I` inverts).
- [x] 2. Quick filter with shading; selection across folders (yellow frame, dots, Esc).
- [x] 3. File operations with journal and undo: create folder/file, copy, move, trash,
      rename (single); conflict dialog; worker with progress; watcher + flash.
- [x] 4. Worklist: automatic entries, pinning, `Shift+1…9` quick move, persistence.
- [x] 4b. Worklist → spaces: remembered place, active space roots the path, `Tab` picker with move/copy, keycaps on the right.
- [x] 5. Preview: text + highlight, folder info, selection info; images, EXIF, PDF, video.
- [x] 6. Folder size scanner and cache.
- [x] 7. Multi-rename dialog (Figma style) and `$EDITOR` rename.
- [x] 8. Recursive search `/`.
- [x] 9. Clipboard (paths, files, paste), drag helper, open with default app.
- [ ] 10. macOS and Windows: trash restore (macOS can't restore through the `trash`
      crate: undo of a trash says so), clipboard file lists, release binaries.

Stages 0–9 were built on 2026-12-12 in one go while the user was away; see
[Assumptions](#assumptions-made-while-building) for what was decided without asking.

## Assumptions made while building

Decisions taken without the user, to be reviewed. Each is cheap to change.

| Topic | Assumed | Why |
|---|---|---|
| Total Commander F-keys | Built as aliases (F2 rename, F5 copy, F6 move, F7 new folder, F8 trash, F10 quit) | Cheap, no conflicts; remove if unwanted |
| Trash key | `Shift+D`, `Del`, `F8`; no question for one item in view (undoable), a question for several or for items in other folders | Trash is undoable, but a global selection can reach far |
| New file | `Shift+T` ("touch") | `N` is new folder |
| Go to path | `Shift+G` / `Ctrl+L` with Tab completion | Fast jumps without the mouse |
| Drag helper | `Ctrl+G` (not `Shift+D`, which is trash) | |
| Clipboard | `Shift+P` paths, `Ctrl+C` files, `Ctrl+V` paste files here | GUI habits; `Ctrl+C` cancels a running copy instead |
| Redo | `Shift+Y` / `Ctrl+Y`; `Ctrl+Z` also undoes | |
| Selection after move/copy | Cleared | Like Total Commander |
| Undo of a copy | Removes the copy for good if the original is still there unchanged (same size and mtime; copies keep the mtime), otherwise trashes it | Otherwise undoing "overwrite" would restore the wrong item from the trash (the trash picks the newest item with that path) |
| Overwrite of a folder | The old folder goes to the trash as a whole (no merge) | Simple and undoable; merging is a later feature |
| Cross-filesystem move | Copy, then trash the source | Safer than deleting |
| Space slots | Stable: new spaces take a free slot or the least recently used unpinned one; `W` adds (pinned) or toggles the pin; removing only in the picker (`x`) | Number keys need to stay put for muscle memory; no accidental overwrites |
| New spaces | From: new folder, target of copy/move (not plain visits) | Visits would flood it |
| Active space | The deepest space containing the shown folder; its place is updated on every visit | "Modified by using them" |
| Left / Right | Left: parent. Right: into a folder, or read a file in a wide preview (never opens it). Enter opens, Backspace goes up | A history back/forward (IDE style) was tried and dropped: going "back" landed in unexpected folders and was confusing; Right opening files by accident was a risk |
| Capitals in search | Commands: go to the hit first, then run (Q quits directly) | Search ignores case, so capitals are free |
| Copy to a space | `Tab`, `c`, digit | Ctrl/Alt+Shift+digit aren't reported by most terminals |
| Holding Shift highlights keycaps | Not built; keycaps always visible | Needs kitty's "report all keys"; Konsole doesn't |
| Folder size reuse | A total confirmed this session is reused for 10 minutes if the folder's mtime is unchanged | Balance between freshness and scanning cost |
| Sizes cache | Only folders that were shown are saved (max 20 000) | Keeps the file small |
| Search | Breadth first, skips `.git` and `node_modules`, max 500 000 entries, hidden files only when shown | Noise and memory |
| Filter characters | Lowercase letters, digits and punctuation except `/ ? ~` and the Shift-digit characters | Those are commands |
| Preview of a selection | Moved to the selection panel on the left | The user's choice |
| `--dump` | Hidden flag rendering one frame as text | No tmux on the build machine; useful for tests of the layout |

## Later

- Holding Shift highlights space keycaps (kitty "report all keys").
- Archives: see [archives.md](archives.md).
- Drives (USB sticks): see [drives.md](drives.md).
- Quick edit in the preview: see [quick-edit.md](quick-edit.md).
- Video playback in the preview (parked): see [video-playback.md](video-playback.md).
- Release and packaging. Done (2026-12-13): CI on every push (Linux, macOS, Windows,
  clippy and tests; the Nix flake built), the release workflow (binaries on a `v*` tag),
  AUR recipes (`lazyfile`, `lazyfile-bin`, `lazyfile-git`) and a Nix flake in
  `packaging/` and `flake.nix`. Decided: no macOS signing for now (Apple's $99/year
  notarization); terminal tools reach macOS through Homebrew and `cargo install`, which
  don't quarantine. Open: a Homebrew tap; publishing to the AUR (by hand, after the first
  release). Before announcing: a week or two of daily use and a careful review of `ops.rs`.
- Folder merge on copy.
- Remember sort and hidden setting per folder.
- A config switch `selection = "per-folder"` if the global selection feels wrong.

## Open questions

- **Shift+digits.** Terminals send `!`, `@`, `#`… for Shift+1/2/3, and which character
  depends on the keyboard layout. Built: a layout table (`keyboard_layout = "us"` default,
  `"de"`, `"uk"`, `"fr"` or nine characters). With `de`, `/` is Shift+7, so search is also
  on `Ctrl+F`. Konsole's support for the kitty keyboard protocol still to check.
- **Space in the filter.** Space toggles selection; the filter matches parts split at `*`
  (and at spaces in pasted text), so spaces aren't needed.
- **Total Commander aliases**: built (see assumptions); keep or drop after trying.
- **Selection across folders**: built as global; the user isn't sure yet.
