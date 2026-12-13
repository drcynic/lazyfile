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
- [ ] 6. Move to zip (`:zip`) and back (`:unzip`); needs named commands
      (command-line stage 1b) and stage 3's checks.
      Built (zip half): `src/pack.rs` (`zip_folder`: CRC-32 of each file while packing,
      stored for already-compressed types, links as links; `check`: reads every entry
      back and compares size and CRC); `Request::Zip`, `Planned::Pack`, `Step::Packed`
      (undo: trash the zip if unchanged; the folder's `Trashed` step restores it);
      refuses when the free space beside it is less than the folder's size. Not yet:
      `:unzip` (needs stage 3's extraction checks).

## Move to zip

Added 2026-12-13 from the user's backup drive: of ~300 000 files, maybe 100 000 belong to
old packages and builds that can't run anyway. Packing such folders into one zip each
takes the noise out of the drive (counts, search, scans) without losing anything.

| Topic | Decision | Why |
|---|---|---|
| Command | `:zip` (key-less, a named command) on the selection or the focused folder: one zip per folder, next to it (`name.zip`) | Rare and heavy: a command, not a key |
| Format | Zip (zip64 for large ones), deflate; files already compressed (jpg, mp4, zip, …) stored | Zip keeps a central directory: its file list (names, sizes, dates, CRC-32) is read in one go from the end of the file, so browsing it doesn't touch 50 000 files. Opens on Windows and macOS without tools. tar.gz has no index (the whole archive must be read) |
| No extra index | The zip's central directory *is* the index; the drive index and snapshots list the zip as a file, and browsing it uses stage 2 | Nothing to keep in step |
| Safety | Write `name.zip.part`, read it back and check every entry (size, CRC-32) against the source, rename to `name.zip`, then trash the folder. Journaled before it runs; stops at the first error and leaves the folder untouched | "Copy, verify, then trash the source", as for cross-device moves |
| Undo | Restore the folder from the trash, trash the zip | Everything undoable |
| What isn't kept | Symlinks are stored as links, never followed; empty folders kept; owners and permissions on unix stored in the zip's extra fields as far as the crate allows. A message names anything that couldn't be stored | No silent loss |
| Space | The trash on an external drive is on that drive: the space comes back only when the trash is emptied. The message says so | Otherwise "zipped, but the drive isn't emptier" is a surprise |
| Unzip | `:unzip` on a zip: extract next to it (stage 3's copy-out with its safety checks), then trash the zip | The way back, also undoable |

## Later

- Nested archives (an archive inside an archive: extract to a temp file).
- Writing into archives (adding to an existing zip).
- Password prompt for encrypted zips.

## Answered

- **Enter on an archive**: like a folder (`Enter` and `→` go in). A subtle hint that it's
  virtual: the archive's name in the list ends in a shaded `/` (folders have a full one).
- **`/` search into archives**: no by default. The search line gets toggles on its right
  (archives, regex, case, …), switched with keys or by clicking.
