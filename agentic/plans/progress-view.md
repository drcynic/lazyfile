# Plan: a progress view for long operations

Written 2026-12-14 from the user's request: copying terabytes to a backup drive runs for
hours, and one footer line (`⟳ Copy 462 items ⣿⣿⣿⡇⣀⣀ 39% · Rock  ctrl-c stop`) doesn't
tell enough: how fast, how long still, what's waiting, what went wrong.

## Where we are

- One worker runs file operations in order (`ops::Worker`); a second, quick lane runs
  new folders, renames and moves on one drive beside it, unless they touch what the
  main lane has queued (`Request::touches`, `App::lane_main`).
- The worker reports `Progress { label, done, total, current, dest }`: bytes done of
  the batch, the top-level item being worked on. Copies report every 1 MiB chunk,
  throttled to one message per 100 ms. Zips report packing and checking (total =
  bytes × 2).
- The footer shows the label, a braille bar, percent, the current item and
  `ctrl-c stop` (clickable). `Ctrl+C` cancels the running batch: a half-written file is
  removed, what's done stays (one undo step).
- Quitting while busy asks: wait, stop, or keep working.

## Goals

1. See at a glance: how far, how fast, how long still.
2. See what's waiting, and what was done (this session).
3. Act: stop the running one, take a waiting one out of the queue, pause and go on.
4. Errors stay readable: the batch that stopped, after which item, why.

Not goals: running several copies in parallel on one drive (slower on disks, not
faster), resuming a copy after lazyfile was closed (see open questions).

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Form | A view in place of the preview, widened like the command output (`cmd_output_shown`): the list stays visible and usable beside it | No modal popup: copying takes hours, working on meanwhile is the point. The command output already set this pattern |
| Opening | A click on the progress in the footer (the part left of `ctrl-c stop`); the named command `:jobs` (alias `:progress`); no default key | The user's request; keys are scarce, and a command keeps it findable in the palette. A key can be bound in the keymap |
| Closing | `Esc` (when the view has focus) or a click on its `×`; closing never stops anything | The same lesson as the target panel: Esc must not be ambiguous |
| Running job | Label; a wide braille bar; bytes done of total; files done of total; speed (moving average over ~5 s) and time left; the current item and, for a file over ~64 MiB, its own bar | Speed and time left are what one wants for hours-long copies; the per-file bar shows a 40 GB video isn't stuck |
| Phases | Shown by name where a batch has them: zip "packing" then "checking"; a move to another drive "copying" then "moving the originals to the trash" | These phases have very different speeds; one bar alone misleads |
| Queue | The waiting requests in order, each with its label, lane, and why it waits ("touches the running copy") | Since the quick lane, the order isn't obvious any more |
| Taking out | `x`/`Delete` on a waiting job takes it out before it starts (nothing to undo) | Cheap: the worker only has to skip it |
| Pause | `p` pauses the running job between chunks (the worker waits on a flag), `p` again goes on; the footer says `paused` | Frees the disk for something else without losing the progress. Never mid-write: a chunk is finished first |
| Done | This session's finished batches, newest first: label, time taken, average speed, ✓ or the error; `u` on one is the normal undo (only the newest can be undone) | One place to read errors that the toast showed for 8 seconds |
| Errors | A batch that stopped stays at the top of "done" in red until seen; the footer shows `✗ 1` until the view was opened | The user missed a failure message before (the read-only rename) |
| Reporting | `Progress` gains `files_done`, `files_total`, `item_done`, `item_total`, `phase`, `started`; the worker counts files up front as it does bytes (it walks the sources already for the total) | The view needs files and per-item numbers; the walk is already paid for |
| Queue state | The worker reports `Queued(id, label)`, `Started(id)`, `Done(id, …)`; requests get an id when sent | `App::pending` and the lanes count, but don't name; ids let the view and "take out" work |
| Speed | Computed in the app from the reports (bytes over time, exponential average), not in the worker | Keeps the worker simple; the app sees every report anyway |

## Sketch

```
 Jobs ─────────────────────────────────────────────── ×
 ⟳ Copy 462 items → _music                  paused? no
   ⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⡇⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀  39%
   8.7 G of 22.6 G · 180 of 462 items · 41 MB/s · 6 min left
   now: Rock/Faith No More - The Real Thing/07.mp3
 ctrl-c stop   p pause

 Waiting
   Move 3 items → Archive        main lane, after the copy
   Rename 1 item                 waits: touches the copy's target

 Done
   ✓ New folder _mp3             now
   ✗ Rename 1 item               TomsArchive2021 is read-only (hfsplus)
   ✓ Zip demos                   2 min · 120 MB/s
```

## Stages

- [ ] 1. Reporting: ids, `Queued`/`Started`/`Done(id)` events, files and per-item
      counts, phases; speed in the app. Tests on the event order and numbers.
- [ ] 2. The view: running job, waiting, done; opened by a click on the footer progress
      and `:jobs`; closes with Esc/×. Footer `✗ n` for unseen errors. README.
- [ ] 3. Acting: take a waiting job out, pause and go on.
- [ ] 4. Maybe: a desktop notification when a long job (> 1 min) ends while the
      terminal isn't focused (`notify-send` if present, optional like the other tools).

## Open questions

- Resume a big copy after lazyfile was closed or the drive was unplugged? The journal
  knows what was done; skipping items already there (same size and date) would make a
  re-run cheap. Probably a "copy again, skip what's there" option in the conflict
  dialog rather than real resuming.
- Should the quick lane's jobs show in "done" at all, or only when they fail? (They're
  over before one could look.)
- Throttle the copy for a drive while another job reads from it? Probably not: one
  main lane already keeps disk work in order.
