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
| Spaces picker | In two-panel mode `Tab` switches lists; the picker moves to another key there (open question). Digits jump the **active** list to a space | "Tab, 3, Tab" aims the target quickly |
| Move and copy | `m`/`c` go to the other list's folder (the selection, else the focused item), as F6/F5 in Total Commander | The target panel's job, without a separate thing to aim |
| Selection | One selection, as now (it may span folders) | Selection first stays as it is |
| Sidebar and preview | Both stay, at 70% of their usual width. If that leaves too little (narrow terminal or large font), the preview goes first, then the sidebar | The preview matters (user, 2026-12-15); hiding only when there's no room |
| Reading a file | `→` reads the file as now: the preview takes the room, the lists narrow | Unchanged behavior |
| Leaving | `Esc` leaves two-panel mode, but only when there's nothing else to cancel (filter, selection) | One Esc too many must not throw away the layout |
| Entering | The key that opened the target panel (`ctrl-left`) opens two panels; the second list starts in the last target folder | No new key to learn |
| The target panel | Removed (code, docs, its `×`, swap) once stage 1 works | Two ways to do the same thing is one too many |

## Stages

- [ ] 1. Two lists with a fixed ratio: per-list state (folder, cursor, filter, history),
      `Tab` switches, `m`/`c` to the other list, `Esc` leaves; sidebar and preview at
      70%, the preview hidden when there's no room. The target panel removed. README.
- [ ] 2. The sliding divider on `Tab`, entering and leaving.
- [ ] 3. Details: spaces per list, the mouse (a click on the narrow list makes it
      active, dragging a file across moves it), remembering the layout across restarts.

## Open questions

- Which key opens the spaces picker in two-panel mode (`Tab` is taken)? Maybe `'` or
  `alt-s`; digits keep working.
- What the narrow list shows: names only, or names and a dimmed size when it fits?
- The minimum widths before the preview, then the sidebar, give way (measure in use).
- Where the search (`/`, `Ctrl+F`) runs: in the active list, over its folder (likely).
