# Plan: drive index, snapshots and sync

Written 2026-12-13 from the user's use case: a backup drive (exFAT, external SSD, used on
Linux, macOS and Windows) with ~300 000 files.

Goals, in the user's words:

- Folder sizes and search must not take minutes on a big, slow drive.
- "What's actually new on this drive?" (the user already keeps dated text listings of
  the drive, written by a script).
- "Virtual drives": know what's on a drive while it isn't plugged in, and plan what to
  copy where.
- Total Commander's "Synchronize directories", which pairs well with comparing snapshots.

## What was measured

- `du -s` over a 420 GB folder of ~270 000 files on that drive: 233 s, of which 228 s
  were system time (one core at 100 %). The cost is the exFAT driver looking up every file,
  not USB and not lazyfile. Reading file contents is fast; per-file metadata is slow.
- ~~So the only big win is to look up fewer files.~~ Measured the same day: `find`
  reading only the names (no lookups) over the same folder took 204 s for 325 000
  entries; `find -type d` (52 856 folders) 201 s. A second run right after was as slow:
  the kernel doesn't keep it. **Reading the folder listings themselves is the cost** on
  this drive, not looking up files. Skipping unchanged folders still needs every
  folder's listing to see the dates, so it saves almost nothing here.
- So the index has to be **used without checking it first**: answers come from the
  index at once (marked with its date), and a full check is a slow background walk
  that corrects them. Only the shown folder is read at once, as now.

## Research: formats that already exist

Looked up on 2026-12-13.

- **Kernel:** nothing that persists. inotify/fanotify see changes only while running;
  changes made on another computer are invisible. btrfs/zfs can diff snapshots, exFAT
  can't. Nothing to build on for this drive.
- **locate, Baloo, Tracker:** paths only, or desktop-specific and usually skipping
  external drives. Not used.
- **ncdu JSON export** (`ncdu -o`, documented at dev.yorhel.nl/ncdu/jsonfmt):
  `[1, 2, {progname, progver, timestamp}, [root-info, …]]`; a folder is an array whose
  first element is its info, files are objects. Fields: `name`, `asize`, `dsize`, `ino`,
  `nlink`, `read_error`, `excluded`, `notreg`, `dev`; with `-e` (extended) also
  `uid`, `gid`, `mode`, `mtime` (UNIX seconds, may carry a fraction). The root's name is
  its absolute path. ncdu 2.x still reads and writes it (`-o` / `-f`, zstd with `-c`)
  and calls it the recommended format for other tools. **gdu reads and writes the same
  format** (`-o` / `-f`, with `mtime`). Both browse an export offline.
- **ncdu binary export** (ncdu ≥ 2.6, `-O`): zstd-compressed blocks of CBOR items,
  fully documented, but gdu doesn't read it. Reading it is optional, later.
- **mtree** (BSD; text, one line per file, keywords `type size time sha256digest …`;
  odd bytes in names escaped as `\ooo`): its tool compares a folder against a saved
  file and reports what differs. `bsdtar --format=mtree` writes it on Linux (it can't
  compare); comparing on Linux needs `gomtree` (go-mtree) or a port that is rarely
  packaged. Whether macOS still ships `mtree` is unverified. Good for audits with
  hashes, because the check doesn't depend on lazyfile.

## Decisions (proposed)

| Topic | Decision | Why |
|---|---|---|
| One model | One per-drive index (every folder: its date, its files with size and date) serves as size cache, search source, snapshot and offline map | The user's ideas are one thing used four ways |
| Where the cache lives | On this computer, `~/.cache/lazyfile/index/<filesystem id>`, keyed by the filesystem's UUID, not the mount path | Nothing written onto a backup; same speed; matches wherever the drive is mounted |
| Opt-in | Config `index = ["/run/media/*", …]` (globs). Off by default | Costs disk space and a full first walk; only worth it for big drives |
| Cache format | lazyfile's own compact binary (zstd), loaded lazily per drive | Speed; never shared, so nothing to piggyback on. ~300 000 files is tens of MB in memory (the user: ~100 MB is fine) |
| Trusting the index | Sizes, stats and search answer from the index at once, shown as estimates with the index's age; the background walk (as now, low priority) confirms and corrects, then saves the index | Measured: a check of the whole tree costs as much as a full scan on exFAT |
| Faster rescans (where it helps) | Read each folder's name list (cheap); look up only subfolders; a folder whose date is unchanged keeps its files' totals without looking them up. Those totals are shown as estimates (`~`) until a full count confirms them | Adding, removing, renaming changes the folder's date; a file changed in place doesn't. The design in `lazyfile.md` (Folder sizes) already said this |
| Snapshot format | ncdu JSON, extended (with `mtime`), optionally zstd. File name `<label>-<date>.ncdu.json` | A standard: readable by ncdu and gdu without lazyfile |
| Audit format | mtree with `size time sha256digest`, written by the "verify" step | Hashes; checkable with mtree tools, independently of lazyfile |
| Recognizing snapshots | By content (first bytes), not only by extension: ncdu JSON (also zstd), later ncdu binary, mtree (`#mtree`), the user's script format | Files renamed or written by other tools still open |
| Comparing | By relative path, then size and date. A date that differs by exactly whole hours, or by up to 2 s, with the same size counts as the same | exFAT keeps time zones loosely and FAT times coarsely; three operating systems write this drive. Otherwise thousands of false "changed" |
| Moves | A file gone in one place and new in another with the same name, size and date is shown as "moved?" (a guess); hashes confirm it | Good enough for backups; honest about being a guess |
| Hashes | Separate and optional ("verify"); incremental (only new or changed files after the first run) | Catches silent corruption, which matters for a backup; reading contents is fast even on exFAT (~1 GB/s → ~7 min per 400 GB) |
| Opening a snapshot | `Enter` (`l`) on a snapshot file opens it like a drive: a read-only virtual drive in the sidebar's Drives section, dimmed, with its date. Browsing, sorting, search, folder stats work; previews and file operations don't (with a message) | Answers "is that file on the backup?" without fetching the drive |
| Actions without keys | Named commands on `:` (`:snapshot`, `:compare`, `:verify`); the list of matching commands while typing is the palette | Decided 2026-12-13, see "Actions without keys" below |
| Path lists | Plain path lists (`find .` output: one path per line, `./` first) open like snapshots, as a list without sizes and dates; compared with a snapshot they show added and removed files only | The user's existing listings; the same reader as piped lists (command-line stage 0) |
| Sync | Total Commander's "Synchronize directories", rebuilt: compare two trees, show the differences as one list with directions, let the user change directions, then run the copies through the normal journaled operations | See "Sync" below |

### Actions without keys

lazyfile has no menu, and rare actions (write a snapshot, verify) shouldn't take a key.
Other tools solve this in three ways:

- **Command palette** (VS Code `Ctrl+Shift+P`, Sublime, Zed): type a few letters of the
  action's name, Enter runs it.
- **Named commands** (vim, ranger, helix: `:name`): lazyfile's `:` is already the shell
  line, so this would need a second prefix.
- **Runnable help** (lazygit: `?` lists the keys of the current view, filterable, Enter
  runs the chosen one): help and palette in one.

First proposed: lazygit's runnable help. **Decided (2026-12-13): named commands**, with
`:` becoming lazyfile's command line and shell commands moving to `:!cmd`. While typing,
the matching commands are listed with their keys: that list is the palette, and commands
take arguments, which a palette can't. Details in
[command-line.md](command-line.md#named-commands).

### Sync

*Superseded 2026-12-15 by [compare-sync.md](compare-sync.md), which builds on two
panels; snapshots as a side are its stage 5.*

Total Commander: two folders, compare by date, size and optionally contents, a list of
all differences with arrows (`→` copy right, `←` copy left, `=` equal, `≠` differs),
filters to show/hide each kind, per-file direction changes, then "Synchronize".

In lazyfile:

- **Sides.** The current folder against the target panel's folder (the panel exists),
  against a snapshot, or a snapshot against a snapshot.
- **The list.** Flat, like search results, grouped by folder: relative path, both sizes and
  dates, and the direction (`→ ← = ≠ moved?`). The stats sidebar sums the differences
  ("12.3 GB new on the left, mostly `.jpg`"). Toggles for which kinds show; equal files
  hidden by default.
- **Directions.** Proposed by date (newer wins); keys change the focused or selected
  rows' direction, or skip them. A file that is newer on both sides since the last
  snapshot (if known) is a conflict and is skipped until decided.
- **Running.** The copies run as ordinary operations: journaled, overwrites trash the old
  file, undoable, stopping at the first error. No deletes unless the user marks them
  explicitly (`Del` direction), and those go to the trash.
- **Snapshot sides are read-only.** Against a snapshot the list is a "what changed" view;
  it can't copy from a snapshot. Copying towards an unplugged drive is "planned copies"
  (last stage).

## Stages

- [x] 0. While a parent folder is still counting, show the sum of the subfolders already
      known, as an estimate (`~421.9G`), instead of `…`.
      Built: `State.partial` in `sizes.rs`: `want` sums the known direct subfolders of
      queued folders; a root's scan raises it after each subfolder; the preview reads
      "~1.5G so far, counting…".
- [x] 1. The per-drive index: every folder with its files (name, size, date), written
      after a complete walk (size scan or search) of an `index` drive, per filesystem
      UUID; loaded when the drive appears; folder sizes and stats from it at once
      (estimates with the index's age) while the walk confirms them.
      Built: `src/index.rs` (gzip text: `D mtime rel` / `F size mtime name` lines, tabs
      and newlines escaped; `update` drops vanished subfolders; `totals`, `stats`,
      `wanted` with simple globs on mount point or name). The size scanner fills it
      (no second walk): every folder it reads replaces its entry. `Sizes::attach_index`
      (on `Msg::Drives`, by filesystem UUID from `/dev/disk/by-uuid`) loads it in a
      thread and adds its totals as estimates; `stats` falls back to it (cached);
      `index_age` for the preview; saved on `detach_index` and quit.
      Changed from the plan: no zstd (flate2 was there); the cache format is text.
      Linux only for now (UUIDs); macOS later.
      Added: `:index_drive` (a key-less action, `Target::Named`): attaches an index for
      the shown folder's drive and counts it in full (`Sizes::count_all`: a background
      queue after the shown folders, resumed when navigation interrupts it; totals
      confirmed before the index was attached aren't reused). A drive with an index file
      is indexed whenever plugged in; the config isn't written (the file is the record).
- [x] 2. Search from the index: results at once, then corrected by the real walk
      (new ones appear, gone ones disappear); the index is updated by that walk.
      Built: `Index::items` (folder by folder, as the search lists; hidden and
      `.git`/`node_modules` left out), `Sizes::index_items`; `Search::start` takes them as
      a seed: the listing confirms seeded paths (and their sizes) and appends new ones;
      when done, unconfirmed ones are removed (not if it stopped at the limit) and
      everything keyed by path index starts over. Frame: "from the index, checking…".
      Changed from the plan: the search's own walk doesn't update the index (the size
      scanner does); could be added if searches turn out to be the usual full walk.
- [ ] 3. Named commands (command-line stage 1b); `:snapshot`, `:compare`, `:verify` use them.
- [x] 4. Snapshots: "Write snapshot" (ncdu JSON) for a drive or folder; opening a snapshot
      file (`Enter`) mounts it as a read-only virtual drive. Read ncdu/gdu exports too.
      Built 2026-12-15, for the user's support case (someone sends a snapshot of an
      installation; compare against it): `:snapshot` and `lazyfile snapshot FOLDER [-o
      FILE]` (no screen, for instructions); a per-file `xxh3` field (XXH3-64, a fast
      checksum: the user chose it over a cryptographic hash); opened like an archive
      (`archive::Format::Snapshot`, recognized by content), not as a sidebar drive yet;
      zstd exports not read. ncdu/gdu reading our files: not verified yet (neither
      installed here).
- [ ] 5. Compare and sync: two live folders (main list and target panel) first.
- [ ] 6. Compare against snapshots ("what's new since …"); plain path lists too.
      Partly built 2026-12-15: `:compare` with a panel inside a snapshot (or an archive)
      works, read-only, content by checksum. Not yet: plain path lists, "moved?".
- [ ] 7. Unplugged drives stay in the sidebar (dimmed) from their index.
- [ ] 8. Verify: hashes (incremental), mtree export, "corrupted?" in comparisons.
- [ ] 9. Planned copies to an unplugged drive: a queue, reviewed and run when the drive
      appears.

## Open questions

- ~~The user's existing listing format?~~ Plain `find .` output (paths only).
- Where do written snapshots go by default: the drive's top folder (travels with the
  backup, readable everywhere), or a folder on this computer? Maybe ask on writing.
- Is `index` opt-in by globs right, or should every removable drive over N files get one?
- Sync: conflict detection needs a common base (the last snapshot); without one, newer
  wins. Is that acceptable?
