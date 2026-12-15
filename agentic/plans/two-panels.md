# Two panels

Issue #21. The target panel (`target-panel.md`) turned out too cumbersome: it only shows
a folder, you can't work in it. Instead: two real lists side by side, the active one
wide, the other narrow (the target). Tab switches them; Esc leaves the mode. This
replaces the target panel.

```
 Spaces ──── │ ~/Pictures/2026 ─────────────────────────── │ ~/exports ─────── │ Preview ───
 ▌Pictures 1 │   photo-001.jpg            2.1M   10:31     │   2024/           │
  exports  2 │ ▌ photo-002.jpg            2.3M   10:32     │   2025/           │
             │   photo-003.jpg            1.9M   10:33     │   cover.jpg       │
```

## Decisions

| Topic | Decision | Why |
|-------|----------|-----|
| Two real lists | Each list has its own folder, cursor, filter, history and scroll | You can work in either; that's what the target panel lacked |
| Active and target | The active list is wide (about 65% of what the lists get), with sizes and dates; the other is narrow (names, a dimmed size where it fits) and is the target | lazyfile keeps one thing in focus; the narrow one shows where things go |
| Switching | `Tab` makes the other list active; the divider slides (~150 ms, on the existing animation timer) | Muscle memory from commanders; the slide shows what happened |
| Spaces picker | In two-panel mode `Tab` switches lists; `Shift+Tab` opens the picker there. Digits jump the **active** list to a space | "Tab, 3, Tab" aims the target quickly |
| Move and copy | `m`/`c` go to the other list's folder (the selection, else the focused item), as F6/F5 in Total Commander | The target panel's job, without a separate thing to aim |
| Selection | One selection, as now (it may span folders) | Selection first stays as it is |
| Sidebar and preview | Both stay, at 70% of their usual width. If that leaves too little (narrow terminal or large font), the preview goes first, then the sidebar | The preview matters (user, 2026-12-15); hiding only when there's no room |
| Reading a file | `→` reads the file as now: the preview takes the room, the lists narrow | Unchanged behavior |
| Leaving | `Esc` leaves two-panel mode, but only when there's nothing else to cancel (filter, selection) | One Esc too many must not throw away the layout |
| Entering | The key that opened the target panel (`ctrl-left`) opens two panels; the second list starts in the last target folder | No new key to learn |
| The target panel | Replaced: its code became the narrow list (with a cursor, filter and history), its docs rewritten; its `×` stays as "back to one panel" | Two ways to do the same thing is one too many |

## Stages

- [x] 1. Two lists with a fixed ratio: per-list state (folder, cursor, filter, history),
      `Tab` switches, `m`/`c` to the other list, `Esc` leaves; sidebar and preview at
      70%, the preview hidden when there's no room. The target panel removed. README.
- [x] 2. The sliding divider on `Tab` (and Ctrl+arrows changing sides) and on entering:
      150 ms, eased (cubic out), on the 16 ms animation frames. Opening, the sidebar
      and the preview narrow from their one-panel widths while the other list grows
      from nothing. Leaving stays instant (after closing there's nothing left to draw;
      it would need the panel kept for the slide).
- [ ] 3. Details: spaces per list, the mouse (a click on the narrow list makes it
      active, dragging a file across moves it). Remembering the layout across restarts:
      done (2026-12-15) with the session (`session.json`).

## Open questions

- What the narrow list shows: names only, or names and a dimmed size when it fits?
- The minimum widths before the preview, then the sidebar, give way (measure in use).
- Where the search (`/`, `Ctrl+F`) runs: in the active list, over its folder (likely).

## Notes from building stage 1

- Built on the target panel's code: the active list is the app's list as before; the
  other list is the panel, which now keeps a filter, a history and the name under its
  cursor. `Tab` swaps that state with the list's (a swap isn't a visit). Each list
  keeps its column; the wide one moves.
- `Ctrl+←` on a file without two panels opens them where they were last (it was a
  hint before). Two panels on the same folder are allowed (they were refused).
- The narrow list's `×` stays: it goes back to one panel. A click elsewhere on the
  narrow list switches, as it swapped before.
- First sizes on 160 columns: sidebar 22, lists 65/35 of the rest, preview 38. The
  preview goes when the lists would get under 70 columns, the sidebar under 60.

## Changes after trying stage 1 (2026-12-15)

- `Ctrl+←`/`Ctrl+→` put the other list on that side and never change which list is
  active (`Ctrl+→` swapped before). On a file they move it into the other list when
  it's on that side. The `swap_panel` action keeps its name (configs) for `Ctrl+→`.
- The narrow list is framed like the active one, in quiet colors (SURFACE1), its space
  as a tab in the title; the orange line, the rule and the `×` are gone.
- The line from a space in the sidebar joins whichever list is beside the sidebar.
- While the divider slides across, the size and date columns fade: in on the list
  becoming wide, out on the one becoming narrow (drawn there only during the slide,
  while its rows have room). Not on opening: the sizes were already there.
- `Ctrl+X` swaps the sides (2026-12-15, asked for): the active list keeps its folder,
  cursor, selection and stays active; only `active_left` flips, with the slide across.
  (Total Commander's `Ctrl+U` swaps the folders instead; here `Ctrl+U` clears the filter,
  and keeping the active list's place loses nothing.)
