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
| Read-only | ~~Nothing inside an archive is changed~~ Changed 2026-12-15: zips can be changed inside (see *Writing into archives*); other formats stay read-only and those keys say "read-only: archive" | The user wants an archive to work like a folder: select, delete, rename |
| Copy out | `C` (or drag) on items inside an archive extracts them into a real folder: journaled as created files, undo trashes them | Fits "everything undoable"; the archive itself is untouched |
| Move out | Copy out, then the entries leave the archive (a rewrite, as below) | Possible now that zips can be rewritten safely |
| Safety | Entries with `..`, absolute paths or drive letters are refused; symlinks inside archives are listed but not extracted as links; extraction stops when the written size exceeds the declared one (zip bombs). ~~A size limit (config, default 10 GB)~~ Changed 2026-12-18: no limit; the declared (unpacked) sizes must fit in the free space first, which refuses an honest bomb, and the per-entry check stops a lying one | A fixed limit only gets in the way of a big archive you mean to unpack |
| Sizes | Inside: uncompressed sizes; a folder's size is the sum of its entries from the index. The archive file itself shows its file size | Matches what extracting would take |
| Look | The archive shows in the list with an archive icon and a `▸` hint; inside, the path title reads `Downloads/pack.zip ▸ docs/`, the list frame in a different color | Clear that this isn't a real folder |
| Encrypted entries | Listed with a lock; no preview, no extraction (no password prompt in the first version) | Keeps the first version small |

## Stages

- [x] 1. Preview: an archive's preview lists what's inside (file count, uncompressed
      total, the top entries as a tree) and its extension stats, like a folder.
      Built: `src/archive.rs` (detect by magic bytes, list without unpacking zip
      entries); tar/tar.gz over 512 MB aren't listed in the preview (read-through cost).
- [x] 2. Browse zip/tar/tar.gz: enter, go up and out (`←`/`Backspace`), filter, sort,
      selection, path title, the preview of text and images inside (read into memory
      up to `preview_max_bytes`). Keys that change things say "read-only" for now.
      Built: a place inside is a path through the archive file (`pack.zip/docs`);
      `listing::read_dir` falls back to the archive's index (`archive::split`,
      `index` cached by size + mtime, `children`); folder sizes from the index, no
      size scans or watcher inside. Files inside are unpacked to a temporary file
      (`$TMPDIR/lazyfile-$USER/<hash>/name`, checked against the declared size) for
      the preview (up to 512 MB) and for opening with their app (up to 2 GB), rather
      than read into memory: every preview kind works that way. Entered: archive kinds
      by name plus zip-based types (`.jar`, `.nupkg`, …), confirmed by content; a
      `.docx` still opens with its app. `/` inside says it comes later.
- [x] 3. Copy out with `C`, `Ctrl+Shift+digit` and drag, also to the other of two panels:
      journal, undo, the safety checks above. Tests with crafted archives (`..`
      entries, a bomb). `:unzip`.
      Built 2026-12-18: `archive::extract` unpacks one item (a file, or a folder with
      everything below; empty `inner`: the whole archive) to a path that must not exist.
      Every name below it is checked from the index *before* anything is written; each
      file must come out at its declared size (zip also checks the CRC-32); dates kept
      (zip times are local, as `:zip` writes them), unix permission bits kept (no
      setuid). Links and special files are skipped and the message counts them
      (`Batch::note`). A failed item removes what it had written (it made the folder).
      In `ops`: `Planned::Extract`, journaled as `Step::Copied` (from = the path through
      the archive): its undo trashes the copy if unchanged, as for any copy whose
      original isn't there. Move out says it comes with stage 4. A tar(.gz) is read
      through once per selected item (fine for zips, slow for many items of a big
      tar.gz). Drag into other apps (`Ctrl+G`) and the files clipboard (`Ctrl+C`) still
      need real files.
      Two commands unpack archives (the selection or the focused one) beside
      themselves: `:extract` (alias `:unpack`) keeps the archive, `:unzip` then trashes
      it (the user asked for both, 2026-12-18; `:unzip` mirrors `:zip`, which replaces
      the folder, `:extract` is the common word for keeping the source). One item at
      the top (`photos.zip` holding `photos/`, as `:zip` makes them) comes out as it
      is; several go into a new folder named after the archive (`pack.tar.gz` →
      `pack/`). An existing name there is refused. Undo trashes what was unpacked
      (and brings the archive back after `:unzip`).
- [ ] 4. Writing into zips: the rewrite (`.part`, raw copy of untouched entries,
      check, trash the old), then delete and rename inside, new folder, move out.
- [ ] 5. Copy and move into a zip; `:new_zip` from the selection.
- [ ] 6. More formats through `bsdtar`/`7z` when installed (read-only).
- [ ] 7. `/` search inside an archive (the index is already in memory).

Built earlier (the zip half of `:zip`): `src/pack.rs` (`zip_folder`: CRC-32 of each file
while packing, stored for already-compressed types, links as links; `check`: reads every
entry back and compares size and CRC); `Request::Zip`, `Planned::Pack`, `Step::Packed`
(undo: trash the zip if unchanged; the folder's `Trashed` step restores it); refuses when
the free space beside it is less than the folder's size.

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
| Unzip | `:unzip` on a zip: extract next to it (stage 3's copy-out with its safety checks), then trash the zip. `:extract` does the same and keeps the zip | The way back, also undoable |

## Writing into archives

Added 2026-12-15 from the user's request: "entering is just a virtual folder, with
selection, deletion, renaming files, etc." and "creating an archive".

| Topic | Decision | Why |
|---|---|---|
| Which | Zip only (and zip-based types the user enters: `.jar`, `.epub`, …). tar, tar.gz and the tool-backed formats stay read-only | Zip has a central directory and the crate writes it; tar.gz would need recompressing everything and has no index |
| How | Every change (delete, rename, new folder, copy or move in, move out) writes the whole archive again as `name.zip.part` beside it: untouched entries are copied raw (no recompressing), changed ones added; then every entry is read back and checked (size, CRC-32) as `:zip` does; then the old archive goes to the trash and the new one takes its name | "Copy, verify, then trash the source": a crash midway leaves the old archive whole |
| Journal and undo | One step per change: the old archive trashed, the new one created. Undo restores the old archive and trashes the new one if it's unchanged (size + mtime), like any undo | Everything undoable, with the machinery that exists |
| Delete inside | Entries leave the archive; they don't go to the trash themselves, but the whole old archive does, so undo brings them back | There's no trash inside an archive; the old archive is the safety net |
| Batching | One rewrite per operation (deleting 50 selected entries is one rewrite) | Rewriting is the cost; once per operation keeps it bounded |
| Room | The rewrite needs the archive's size free beside it; refused otherwise (as `:zip`) | No half-written archive on a full disk |
| Big archives | The rewrite runs in the worker with progress, like a copy; the list updates optimistically | The UI never waits on the disk |
| Creating | `:zip` keeps its meaning (each folder into its zip, the folder to the trash). New: copying or moving into a zip works like into a folder (with two panels: the other list inside a zip). And `:new_zip` packs the selection into a new zip, asking its name (default: the folder's name, or the single item's), the originals stay | Copy into an archive is what two panels make natural; a named command for a fresh one |

## Later

- Nested archives (an archive inside an archive: extract to a temp file).
- Password prompt for encrypted zips.

## Answered

- **Enter on an archive**: like a folder (`Enter` and `→` go in). A subtle hint that it's
  virtual: the archive's name in the list ends in a shaded `/` (folders have a full one).
- **`/` search into archives**: no by default. The search line gets toggles on its right
  (archives, regex, case, …), switched with keys or by clicking.
