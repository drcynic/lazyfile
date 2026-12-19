# Plan: duplicates (this file exists elsewhere already)

Goal: when you look at a file, lazyfile tells you if the same content already exists in
another folder ("also in ~/project/2024/"). While sorting, a file with a copy elsewhere is
usually sorted already and can be trashed. Hardly any file manager says this.

Written 2026-12-19. Part of [sorting-workflow.md](sorting-workflow.md).

## Why

Sorting a download folder means asking for every file: do I have this already? Today
you have to remember. Even an incomplete answer ("found a copy in a folder lazyfile
knows") saves a lot of work.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Staged comparison | 1. Size: most files have no other file of the same size. 2. A quick hash of the first and last 64 KB. 3. A full hash only for files still matching | Hashing everything is expensive; most of it is never needed |
| Hash | A fast non-cryptographic 128-bit hash (xxh3-128 or BLAKE3) | Speed matters; this is for spotting copies, not for security. The full hash is checked before anything is trashed |
| Index | In the state folder, on this computer only: path, size, mtime, quick hash, full hash where known. An entry is stale when size or mtime changed and is hashed again | Local and private; cheap to keep current |
| What fills it | Every file lazyfile copies, moves or previews is hashed in a worker. And an explicit "find duplicates" for chosen folders (`~`, bookmarked folders), run in the background with progress | Grows from use for free; complete where you ask for it |
| What shows | In the preview's facts: "also in ~/project/2024/ (same content)" with the other paths; a small mark in the list's row | Says *where*, so you can decide; a bare mark isn't enough |
| Trashing a duplicate | Ordinary trash (`X`), journaled. A "this has a copy" hint never trashes by itself, and before saying "same content" for a trash decision the full hash is compared | File safety ([CLAUDE.md](../../CLAUDE.md)) |
| Results as a list | "Find duplicates" ends in a list of groups, later a collection ([collections.md](collections.md)) | Working through doubles is a sorting task too |
| Network and slow drives | Not hashed in the background; only on an explicit run | Reading gigabytes over a network to answer a question nobody asked is wrong |
| Never blocks | Hashing runs in workers; the preview shows what is known now and fills in | The UI never waits on the disk |

## Stages

- [x] 1. The hash index: model, staged hashing, staleness by size and mtime, saved in the
      state folder. Tests in a temp dir (copies, a changed file, same size with different content).
      Built: `src/dupes.rs`, `HashIndex` (path → size, mtime in ns, quick xxh3-64 of the
      first and last 64 KB with the size, full xxh3-128 computed only when size and quick
      match). Answers to the open questions: xxh3 (already a dependency for snapshots);
      at most 500 000 files, the ones seen longest ago go first; empty files and symlinks
      are never indexed; a hard link is never a copy (Unix: device and inode; Windows:
      the same canonical path). Text file `hashes.txt` in the state folder.
- [x] 2. Hashing in the background for files copied, moved or previewed.
      Built: `dupes::spawn`, a worker with `Job::{Seen, Moved, Gone, Look, Save}`. Of
      several previews waiting only the last is looked up. `op_done` sends what moved
      (entries follow, a folder's too), was copied (files) or trashed. Saved every two
      minutes when changed, and on quit (waiting two seconds at most). Not over a network
      (`sizes::is_remote`, and Windows share paths). Config `duplicates = true`. Tests keep
      the index in memory (`Env::hashes: None`).
- [x] 3. The preview's "also in…" fact and the row mark.
      Built: `App::copies` (the previewed file's copies, from `Msg::Copies`) shows as
      "Also in" with up to three folders (cut at the start; " as other-name.jpg" when the
      name differs), then "same content" or "and N more". `App::has_copies` marks rows
      with ` ≡`. Only files the index has seen are known: a copy never previewed, copied
      or moved isn't found until stage 4 runs over its folder.
- [x] 4. "Find duplicates" for chosen folders, as a named command, with progress; the result
      as a list of groups.
      Built: `:find_duplicates` (area files) on the focused folder or this one. The
      worker walks it (`files_below`: no links, not into `search_skip`, 200 000 files at
      most) and groups (`HashIndex::groups`: sizes from `stat` first, only shared sizes
      read). The groups show as a finished command's output (`CmdLine::show_text`): a
      line with the count and the space the extra copies take, then each group's size,
      how many, the paths; their rows get the ` ≡`. Progress is a note at the start and
      the result at the end, no running count. While it runs, previews wait for their
      "also in" (one worker). A collection replaces the text later
      ([collections.md](collections.md)).
- [x] 5. README and CHANGELOG.
      Built with each stage.

## Open questions

- **Which hash:** xxh3-128 (fastest) or BLAKE3 (fast, and good enough to call a match
  certain)? With the full-hash check before trashing, xxh3 is probably enough.
- **Index size:** a home folder can have millions of files. Cap the index, or keep only
  files above a size (small files are cheap to compare on demand)?
- **Hard links and symlinks:** same file, not a copy. Never call them duplicates.
- **Folders as duplicates** (a whole unpacked archive already sorted in): later, from the
  file hashes.
