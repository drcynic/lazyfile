# Plan: compare and synchronize folders

Written 2026-12-15 from the user's request: a compare/synchronize view, learning from
Total Commander (which has "Compare by content" for two files and "Synchronize
directories" for two trees), with options like ignoring dates; a full view, with the
preview at reduced width, no spaces sidebar. It replaces the "Sync" section of
[snapshots.md](snapshots.md#sync), which was written before [two panels](two-panels.md)
existed; snapshots as a side stay there and come in a later stage here.

## Decisions (proposed)

| Topic | Decision | Why |
|---|---|---|
| Entry | `:compare` with two panels open: their two folders. With the right list active, the left one becomes active first, so left is left. With one panel: a toast, "Compare only works in the two-panel layout" (decided 2026-12-15). No key by default (bindable as `compare`) | A rare, big action: a command, as the user guessed; two panels already say which two folders |
| One view, not two | Comparing and synchronizing are one view: it opens as a comparison (nothing happens), and syncing is the last step in it. Comparing two *files* (a diff) is a separate, later thing (the preview of a pair, see below) | TC's split is between files and trees, not between looking and acting; one list to look at and then act on is simpler |
| Layout | Full view in place of sidebar and list(s): one list of pairs, preview on the right at the reduced width of two panels (hidden when narrow, as there). `Esc` comes back to the two panels as they were | The user's idea; spaces don't help here, the paths do |
| Rows | One row per relative path: name, left size and date, the state in the middle, right size and date. Folders as headings (folded paths, as in the search); a folder that is only on one side is **one row** (`photos/  412 files 3.1G  →`), not 412 | Readable at a glance; a new folder of thousands of files doesn't flood the list |
| States | `=` same, `≠` differs, `→` only left / left newer, `←` only right / right newer, `?` differs but can't tell which is newer (same date, other size) | TC's symbols, which users of it know |
| Compare by | Size and date by default. Options (toggles in the view's top line, each lights up when changed, as every toggle does): **ignore dates** (size only), **date tolerance** (2 s, and whole hours with the same size: FAT/exFAT and time zones, see snapshots.md), **content** (bytes, slow: only for pairs equal by size; streamed, with progress), **names case-insensitive** (for FAT/exFAT/Windows targets) | The user asked for ignoring dates; the tolerances avoid thousands of false "differs" on sticks |
| Shown | Toggles for each state (`=` hidden by default), and subfolders on/off. `search_skip` (`.git`, `node_modules`) is skipped on both sides and counted ("skipped: 2 folders"), never silently | Same rules as the search |
| Speed | Both trees are walked in workers, the list fills in as pairs are known (optimistic UI); a big tree shows progress per side; the size cache/index (snapshots.md) answers what it knows | The UI never waits on the disk |
| Directions | Proposed: newer wins, only-on-one-side copies across, `?` and `≠`-by-content are left undecided (skip) until set. Keys on the focused row or the selection: `→` `←` set the direction, `=` skip, `Del` mark "trash on its side" (never proposed by itself). The bottom line sums it: `→ 12 files 3.2G · ← 4 files 120M · 2 undecided` | Safe by default: nothing is deleted unless asked for, row by row |
| Presets | Later, a "mirror left → right" preset (proposes trashing what's only on the right), shown in red and asked once more | Common for backups, but the dangerous case |
| Running | `Enter` (or `:sync`) asks once with the totals, checks room on each side (`check_fit`, also FAT's 4 GB limit), then runs everything as **one batch** through the normal operations: journaled, an overwrite trashes the old file first, undo takes the whole sync back, stops at the first error and shows it | File safety rules, unchanged; one undo for one decision |
| After a run | The compared rows are re-checked, so the list shows what's still different | Seeing that it worked |
| Preview of a pair | Facts of both sides (size, date, which is newer by how much). For text files that differ: a diff (later stage); images: both, one above the other | Answers "which one do I keep?" |
| Archives, phones | Sides can be folders inside archives (read-only: copying out of them waits for archives stage 3) and phones (slow: progress) | They are folders like any other |

## Stages

- [x] 1. The view, read-only: `:compare` with two panels; walk both sides in a
      worker; rows with states; folders only on one side as one row; size + date with
      tolerance; by content or quick by size and date (`b`; `d` trashes in the list), again with `F5` (`r` renames); what is listed (`f`, not `s`, which sorts elsewhere: changed + new, all, changed; was `=`); `Esc` back.
      Tests with two temp trees. Built (`src/compare.rs`, `Mode::Compare`): the outcome
      arrives whole, with a count of items looked at meanwhile (not row by row yet);
      rows show the folder part of the path dimmed instead of folder headings.
- [x] 2. Directions and syncing: proposed directions, keys to change them, totals, the
      question, the batch through the ops worker, undo as one, the re-check after.
      Built 2026-12-15: `Request::Sync` (each copy carries both sides' stamps as
      compared: anything changed since stops it; replaced files to the trash first; fit
      checked per destination file system). Then (the user: "closer to merging") a selection: `Space` and `a` choose rows, `>` `<` set a direction and choose; `c` arms (nothing chosen: all, cancel unchooses), arrows orange, replaced crossed out, sources yellow; unchosen rows a small dim arrow. Before that: `>` `<` `Space` on the focused row
      (then down), `c` asks in the footer, `u` undoes and compares again. Proposed:
      newer / one-sided goes across, `≠` with neither newer stays; ≠ peach, arrows by
      side, mauve when set by hand. Only listed rows sync (`f` decides). Not yet: setting
      directions on a selection or a whole folder at once, trashing on one side.
- [ ] 3. Content comparison (bytes, for pairs equal by size), case-insensitive names,
      the pair preview with both sides' facts. Partly built (2026-12-15): same size,
      other dates → the contents are read, the same bytes count as the same (the user:
      "if only the date changes, we treat it as equal"); the facts show size and date
      once, or left over right with the changed characters bright. Then (the user:
      "with a fast SSD the only reasonable default") by content by default: every
      same-size pair is read; quick (size and date) behind `b`. Still open:
      case-insensitive names.
- [x] 4. A text diff in the preview for a differing pair. Built early (2026-12-15, the
      user's feedback on stage 1), with a hex comparison for other files: own small diff
      (common start/end trimmed, LCS for the middle up to 4M cells, else replaced whole),
      in a worker; `→` widens it. Same feedback: equal halves with names on both sides,
      faint names where copies would go, `≠▶`/`◀≠` marks, same rows faded, scrollbar.
- [ ] 5. Snapshots as a side (snapshots.md), the mirror preset. ("Moved?" guesses
      became stages 6–8, see [Moves](#moves).)
- [x] 6. Moves found and shown: one-sided files matched across (size, then
      content), folders linked by what moved with them, a diagonal arrow towards the
      other half (teal), `f` lists moved rows, the facts say where to; moved rows
      propose no direction. Built 2026-12-17 (`compare::find_moves`, `Row::moved`):
      a folder's place on the other side can be "the top"; the arrow is fainter when
      only partly moved or not read.
- [x] 7. The focus link: the counterpart's row tinted, a key jumps between the two
      halves, a connection line in the gutter (`╮ │ ╰`, to the edge with `↓ 37` when off
      screen), the pair's preview (paths, "same contents" or the diff).
      Built 2026-12-17: the key is `Tab` (back again with it); the line runs down the
      middle cell and covers the marks of the rows between while focused; off screen it
      ends in `↓`/`↑` at the edge, and the distance went into the facts ("tab: the other
      half, 37 rows down"): no room for digits in the middle. Below the facts: the file's
      preview for a move by content, the diff of the two paths for a probable one.
- [x] 8. Syncing by moving: a moved pair goes as a rename on one side (files, then
      a moved folder as one rename), journaled and undoable like the copies.
      Built 2026-12-17 (`ops::SyncMove`, `Row::move_for`): `>` puts the right one where
      the left one is, `<` the other way; moves run before the copies, the folders the
      target needs are made (Create steps: undo removes them). Only whole moves to a
      named place (`Row::can_move`); partly moved folders and "the top" still copy.
      Both halves chosen make one move. A move checks the source as compared (when its
      row was listed: else only that it is there) and that the target is free.

## Moves

Written 2026-12-17 from the user's request: comparing showed a moved file as "missing
here" plus "new there", and syncing then made a duplicate. Ideas from the user: arrows
pointing up/down to the other side, the counterpart highlighted, jumping there, moving
instead of copying, connection lines.

| Topic | Decision | Why |
|---|---|---|
| Candidates | Only one-sided items: a file only on the left is matched against files only on the right (also files inside a folder only on one side) | Files on both sides are where they were |
| Matching | Same size first (free), then the content: xxh3 checksums, each file read at most once and only when its size occurs on the other side (a snapshot's stored checksums stand in). Same-name candidates are tried first; other names only when few have that size (≤ 3) and from 128 bytes on (two one-byte files `x` under other names are alike by chance, not moved). Empty files only by name. Quick (`b`) or an archive side: name, size and date, marked as probable | Reading is the cost; same sizes across moved files are rare except for tiny ones |
| Folders | A folder only on one side links to where most of its files went, and says how many (`312 of 412`). Where to: the matched file's path with its path inside the folder taken off (`photos/2026/b.jpg` → `archive/photos/2026/b.jpg` gives `archive/photos`), by majority | One row for a moved folder, as for a new one; the place is what a sync needs |
| Rows | Stay one per path: a move is a left-only row and a right-only row, **linked**. Except a rename in place (same folder, whole, each the other's half): one row, the left name as its path, the right one beside it, `≈` in the middle (the user, 2026-12-17: "keep them on a single line with another unequal character"; `≈`, the same contents under another name: a pencil said "edited") | Keeps the list and directions as they are; the link is what arrows, jump and line need |
| Showing | A diagonal arrow in the middle, towards the other half: `↗` `↘` on a left-only row, `↖` `↙` on a right-only one; teal. The bottom rule counts moved pairs. Facts: "moved to …" / "moved here from …", "312 of 412 files", the same contents or probably (name, size, date) | The user's arrows; teal is free in the compare colors |
| Proposed direction | None (like `≠` with neither newer): copying a moved file across makes a duplicate. `<` `>` move it (stage 8) | Where a file belongs has no "newer" side we can trust |
| Filter | `f` gains "moved" | To check moves without the rest |
| Not done | "Moved and changed" (same name elsewhere, other size) is not a move; copies (still at the old place too) are not moves | Guesswork; a duplicate finder is another tool |

## Open questions

- The side pane could show both images, one above the other, for image pairs (the
  user, 2026-12-15). A file on one side only already previews as in the list
  (built 2026-12-15).

- A folder only on one side is one row; opening it to see (and pick among) its files
  waits for stage 2, where directions make it useful.
- ~~Rows arriving as they're found~~ Built 2026-12-17 (the user: "satisfying to see the list
  building"): each pair is read as the walk finds it (states final when shown), rows go
  to the view in batches every 60 ms; moves are linked when the outcome replaces them.
  Choosing, syncing and `Ctrl+X` wait until it's done.
