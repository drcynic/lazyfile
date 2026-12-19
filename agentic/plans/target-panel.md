# Target panel (experimental)

> **Superseded** (2026-12-15) by [two-panels.md](two-panels.md) (issue #21): too
> cumbersome in use, since you can't work in the panel. Kept for the decisions' history.
> Picking a target with `M` / `C` came back (2026-12-19) in the jump list, as part of the
> move flow rather than a panel of its own: [navigation.md](navigation.md).

Issue #2. A thin second column showing another space: where files go. Classic two-panel
sorting without giving up the single-panel layout. Experimental: if it doesn't earn its
place after some days of use, it goes again.

```
 Spaces ─────── │ ▸ exports        │ ~/Pictures/2026 ──────────────── │ Preview ────
 ▌Pictures    1 │   2024/          │   photo-001.jpg     2.1M  10:31  │
  exports     2 │   2025/          │ ▌ photo-002.jpg     2.3M  10:32  │
                │   cover.jpg      │   photo-003.jpg     1.9M  10:33  │
 Selection ──── │   draft.png  ✦   │                                  │
  2025        2 │                  │                                  │
```

## Decisions

| Topic | Decision | Why |
|-------|----------|-----|
| Look | No frame: a line on its left, joined (`─┤`) to its space's number in the sidebar, which turns orange (no background) | After trying it: a full frame was heavy; the line shows which space it is |
| Where | Its own column between the sidebar and the list; the sidebar and the list each give up a fifth of their width, the preview keeps its own | The sidebar keeps the spaces and the selection list in view |
| Narrow terminals | The preview gives way first (below ~110 columns), then the panel doesn't open (with a message) | The list must stay usable; the preview is still there in reading mode |
| Contents | Names only (folders with `/`), scrolling with the wheel, a scrollbar; no sizes or dates | Thin; it shows where things go, not what they are |
| Anchored | The panel shows one space (or drive) and follows it: it is that space's current folder. Moving around in that space later (after a swap) moves the panel with it | A connected tab: the target is a place you chose, not a copy of a folder |
| Focus | The panel has no cursor and no selection of its own. Swapping makes it the main list, and the main folder's space becomes the panel | One place for selection and keys; swapping is how you work "over there" |
| Default target | With the panel open, `M` and `C` go to the panel's folder instead of "here". Without it, they work as now | No new keys: the panel *is* the target. The footer hint says where (`M move → exports`) and the panel's border is highlighted, so it's never a surprise |
| Move or copy | `M` moves, `C` copies, also across disks (copy, verify, trash) | The keys say what they do; the auto choice belongs to Shift+digit sends |
| Landing | Files arriving get the existing landing glow in the panel | Shows it worked, where you are looking |
| Animation | ~250 ms slide when opening, closing and swapping, on the flights' timer | Makes the swap readable; no new machinery |

## Keys (proposed, to try)

- Not open: `Ctrl+←` on a folder opens it; in the picker, `→` on a space opens it
  (`←` did at first: it felt backwards). Open: `→` in the picker puts that space there; `Ctrl+←` on a
  folder puts it there (fourth version: moving folders by accident was the risk); on a
  file it moves the selection or the file into the panel (the next item takes the cursor's row,
  so repeated presses send one after another). Moving into the panel makes no space.
  (Third version, after trying it, 2026-12-13. Risk to watch: with the panel open,
  `Ctrl+←` on a folder moves it rather than opening it.)
- `Ctrl+→` swaps the panel and the list (changed after trying it, 2026-12-13).
- `Esc` closes it: it's a mode. Esc first clears what it clears now (the filter, then
  the selection), then closes the panel, so one Esc never throws away a selection and
  the target at once.
- In the spaces picker: `←` on a space or drive opens it as the panel (anchors it).
- A click on the panel swaps; the wheel scrolls it.

Konsole keeps `Shift+←→` and `Ctrl+Shift+←→`, not `Ctrl+←→`; to check there.

## Stages

- [x] 1. The panel: open/close (`Ctrl+←→`, picker `←`), anchored to a space, names,
      scrolling, scrollbar, layout with the narrow-terminal rule.
- [x] 2. Default target: `M`/`C` into the panel, footer hint, highlighted border,
      landing glow in the panel.
- [x] 3. Swapping (`Ctrl+←` and click), the panel's space follows the folder.
- [ ] 4. The slide animation; remembering the open panel between runs.

Built (stages 1-3): `App.panel` (folder, entries, scroll offset), read with
`listing::read_dir` on open, swap, reload and after each operation; the anchor is the
folder (a swap anchors the list's folder). M/C/F5/F6 go to `target_dir()`; with the panel
they take the selection or the focused item. Hidden while reading or searching. The
glow uses the list's `flash`. Not yet: the slide, remembering the panel between runs,
the panel following its space's place when you move around in it elsewhere.

## Open questions

- Reading mode (wide preview) with the panel open: hide the panel while reading?
- Paste-like flows (`Shift+C` copy here with a selection elsewhere) when the panel is
  open: does "here" still need a way? Maybe `M` with the panel focused after a swap.
- Is the panel shown while searching (results span folders)?
