# Plan: lazyfile, a keyboard-driven file manager TUI

Goal: a single-panel file manager in the terminal that is faster to use than Total
Commander / Double Commander and much easier to pick up than yazi. Same look, patterns
and layout as [lazyissue](https://github.com/pixtur/lazyissue): three panels, a footer
with key hints, Catppuccin Mocha, optimistic actions, undo always one key away.

Written 2026-12-12 from the user's first idea notes.

## Layout

```
┌ Path ──────────┐┌ ~/dev/lazyfile ──────────────── filter: "car" ┐┌ Preview ──────────┐
│ /              ││ 📁 agentic/                     3 ·  2h ago  ││  image / text /   │
│ home           ││ 📁 src/                    ~1.2M ·   4m ago  ││  pdf / video      │
│ pixtur •       ││ 🦀 Cargo.toml                612 ·  10:31    ││                   │
│  ⋯ 12 more     ││ 📄 README.md (faded)        2.1K · 2024-03   ││  EXIF / size /    │
│ dev            ││                                              ││  file count /     │
│▌lazyfile       ││                                              ││  selection list   │
│                ││                                              ││                   │
│ Worklist ───── ││                                              ││                   │
│ [1] ~/Pictures ││                                              ││                   │
│ [2] ~/dev/tixl ││                                              ││                   │
└────────────────┘└────────────────────────── 3 selected in 2 dirs┘└───────────────────┘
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
| Selection scope | **Kept across folders**: a set of absolute paths. Folders holding selected items get a yellow dot in the path panel; footer shows "N selected in M dirs"; frame turns yellow while anything is selected; `Esc` clears | A single panel needs this: select here, walk elsewhere, `Shift+M` |
| Move / copy | `Shift+M` moves the selection into the current folder, `Shift+C` copies; `Shift+1…9` moves the selection straight to worklist entry N | Replaces the second panel of a commander |
| Undo | `Shift+U` undoes, `Shift+Y`/`Ctrl+R` redo. Every operation is journaled (`~/.local/state/lazyfile/journal`) **before** it runs, and the journal survives restarts. Undo checks that the target is unchanged (size + mtime) and refuses otherwise | The user called this important; file ops are the riskiest thing the tool does |
| Delete | Only to the system trash (`trash` crate: freedesktop / Windows recycle bin / macOS). Undo restores from trash. Permanent delete is a separate, confirmed action, not undoable | Makes delete safe to undo |
| Conflicts | Name clashes ask once per batch: skip / overwrite (old file to trash) / keep both (`name (2).ext`) | |
| Long operations | Copies and moves run in a worker; the list updates optimistically with a progress mark; cross-filesystem moves are copy + verify + trash | UI never blocks |
| Dates | < 10 min relative (`3m ago`), today `HH:MM`, this year `12 Mar`, older `2024-03`. Brightness falls with log(age): 100 % today → ~30 % at ≥ 2 years | User's idea; a log scale matches how relevance decays |
| Folder sizes | Background scanner, see [Folder sizes](#folder-sizes). Uncertain values are prefixed `~` | |
| Live updates | Filesystem watcher (`notify`) on the shown folder; new or changing files flash briefly (same animation code as lazyissue) | |
| Recursive search | `/` searches below the current folder by name (fuzzy, `nucleo` matcher), results stream in as relative paths; `Enter` jumps to the file's folder with it focused. Content search later | |
| Rename | `Shift+R`. One item: inline edit, stem selected without extension. Several: Figma-style dialog: *Match* (optional, plain or regex), *Rename to* with tokens `[name]`, `[n]` ascending, `[N]` descending, *start from*, padding; live preview of every new name; clash check before running | Matches the screenshot the user liked |
| Rename in editor | `Ctrl+E` inside the rename dialog: open the names in `$EDITOR`, vidir-style | Power users expect it; cheap |
| Clipboard | `Shift+P`: copy paths of the selection (newline-separated). `Ctrl+C`: copy the files themselves (`text/uri-list` / `CF_HDROP`) so they paste into Figma, Claude, Finder, … | Covers most "drag into another app" use cases |
| Drag and drop | Terminals can't start a drag. Optional helper: if `ripdrag` or `dragon-drop` is installed, `Shift+D` opens a small drag window with the selection | Real DnD without a GUI dependency in lazyfile |
| Path panel | Root → current, one folder per line, current highlighted; yellow dot for folders with selections; when too deep, a "⋯ 12 more" line at one third; click or `Alt+↑` + digits to jump | User's idea |
| Worklist | Below the path: folders recently created, moved/copied into, or pinned. Max 9, keycap markers `1`–`9`. Pinned entries stay; others age out (LRU). Pin with `Shift+W` (next free slot) or `Ctrl+1…9` where the terminal supports it | A move/copy target list without a second panel |
| Holding Shift | Highlights the worklist keycaps, **only where the terminal reports bare modifier presses** (kitty keyboard protocol with "report all keys"); otherwise the keycaps are always shown | Most terminals can't report a held Shift |
| Preview | Text with syntax highlighting (`syntect`), images through `ratatui-image` (kitty / sixel / iTerm2, halfblocks fallback), PDFs via `pdftoppm` (first page), videos via `ffmpeg` (one frame) + `ffprobe` (duration, codec), EXIF via `kamadak-exif`, folders: size, file count, newest file, type breakdown; when a selection exists: the selection list and total size | External tools are optional; missing ones only reduce the preview |
| Icons | Nerd Font icons by default (like lazyissue), emoji or plain ASCII as config options | Not every terminal font has Nerd Font glyphs |
| Config | `~/.config/lazyfile/config.toml`: icons, colors, keys, worklist, size scanner limits. Every setting has a default | |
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

- [ ] 0. Skeleton: `cargo new`, theme, three-panel layout, footer, help popup, event loop,
      README/CHANGELOG, release workflow copied from lazyissue.
- [ ] 1. Browsing: list (folders first, icons, size, faded dates), navigation, path panel
      with "N more", mouse, hidden files toggle, sorting (`Shift+S`).
- [ ] 2. Quick filter with shading; selection across folders (yellow frame, dots, Esc).
- [ ] 3. File operations with journal and undo: create folder/file, copy, move, trash,
      rename (single); conflict dialog; worker with progress; watcher + flash.
- [ ] 4. Worklist: automatic entries, pinning, `Shift+1…9` quick move, persistence.
- [ ] 5. Preview: text + highlight, folder info, selection info; then images, EXIF,
      PDF, video.
- [ ] 6. Folder size scanner and cache.
- [ ] 7. Multi-rename dialog (Figma style) and `$EDITOR` rename.
- [ ] 8. Recursive search `/`.
- [ ] 9. Clipboard (paths, files), drag helper, open with default app (`xdg-open`).
- [ ] 10. macOS and Windows: trash, clipboard file lists, release binaries.

## Open questions

- **Shift+digits.** Terminals send `!`, `@`, `#`… for Shift+1/2/3, and which character
  depends on the keyboard layout. With the kitty keyboard protocol we get the base key.
  Otherwise a layout table (US default, `keyboard_layout = "de"` etc. in the config).
  Konsole (the user's terminal) needs checking for which protocol flags it supports.
- **Space in the filter.** Space toggles selection, so filenames with spaces are matched by
  typing the parts ("my fi" → "my" "fi"? or a fuzzy match). Proposal: the filter is
  fuzzy/substring per word, so spaces aren't needed.
- **Commands that aren't Shift+letter**: `F5`/`F6`/`F7`/`F8` like a commander as aliases?
- **Selection across folders**: the user isn't sure yet. Build it, try it, keep a config
  switch (`selection = "global" | "per-folder"`) if it feels wrong.
- **Rename format.** `[name]`/`[n]` tokens (Figma) or `$name`/`$n`? Proposal: Figma style,
  with buttons in the dialog that insert them.
- Project name ("lazyfile" is a working title).
