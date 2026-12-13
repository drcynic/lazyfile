# Plan: archives as virtual folders

Goal: look into zip and tar archives like into folders: list, filter, sort, preview,
search, and copy things out, without unpacking the archive first.

Written 2026-12-13 from the user's request ("support for archives as virtual folders").

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Formats built in | zip (also `.jar`, `.nupkg`, `.apk`, `.whl`, `.epub`, …: anything that starts with a zip header), tar, `.tar.gz`/`.tgz` | The common ones; small pure-Rust crates (`zip`, `tar`, `flate2`), no tools needed |
| More formats | `.7z`, `.rar`, `.tar.xz`, `.tar.zst`, `.tar.bz2`, `.iso`, … through `bsdtar` (libarchive) or `7z` when installed | General code, optional tools: a missing tool only means that format isn't browsable |
| Detection | By content (magic bytes), the extension only as a hint | `.nupkg`, `.docx` and friends are zips under another name |
| Model | A location is a real folder or an archive plus a path inside it. The archive's index is read once (worker), kept in memory as a tree, cached by path + size + mtime | The UI never waits on the disk; going up and down inside is instant |
| Read-only | Nothing inside an archive is changed: no rename, delete, move or new folder there. Those keys say "read-only: archive" | Changing an archive means rewriting all of it; a crash midway would lose the user's data |
| Copy out | `C` (or drag) on items inside an archive extracts them into a real folder: journaled as created files, undo trashes them | Fits "everything undoable"; the archive itself is untouched |
| Move out | Not offered (would need changing the archive) | See read-only |
| Safety | Entries with `..`, absolute paths or drive letters are refused; symlinks inside archives are listed but not extracted as links; extraction stops at a size limit (config, default 10 GB) and when the written size exceeds the declared one (zip bombs) | Archives come from anywhere |
| Sizes | Inside: uncompressed sizes; a folder's size is the sum of its entries from the index. The archive file itself shows its file size | Matches what extracting would take |
| Look | The archive shows in the list with an archive icon and a `▸` hint; inside, the path title reads `Downloads/pack.zip ▸ docs/`, the list frame in a different color | Clear that this isn't a real folder |
| Encrypted entries | Listed with a lock; no preview, no extraction (no password prompt in the first version) | Keeps the first version small |

## Stages

- [x] 1. Preview: an archive's preview lists what's inside (file count, uncompressed
      total, the top entries as a tree) and its extension stats, like a folder.
      Built: `src/archive.rs` (detect by magic bytes, list without unpacking zip
      entries); tar/tar.gz over 512 MB aren't listed in the preview (read-through cost).
- [ ] 2. Browse zip/tar/tar.gz read-only: enter, go up and out (`←`/`Backspace`), filter,
      sort, selection, path title, the preview of text and images inside (read into
      memory up to `preview_max_bytes`).
- [ ] 3. Copy out with `C`, `Ctrl+Shift+digit` (copies, never moves, out of an archive) and
      drag: journal, undo, the safety checks above. Tests with crafted archives (`..`
      entries, a bomb).
- [ ] 4. More formats through `bsdtar`/`7z` when installed.
- [ ] 5. `/` search inside an archive (the index is already in memory).

## Later

- Nested archives (an archive inside an archive: extract to a temp file).
- Writing into archives; creating one from the selection (`Z`).
- Password prompt for encrypted zips.

## Answered

- **Enter on an archive**: like a folder (`Enter` and `→` go in). A subtle hint that it's
  virtual: the archive's name in the list ends in a shaded `/` (folders have a full one).
- **`/` search into archives**: no by default. The search line gets toggles on its right
  (archives, regex, case, …), switched with keys or by clicking.
