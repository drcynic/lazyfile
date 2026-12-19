# Plan: dialogs docked to the list

Goal: dialogs such as rename stop being centered popups that cover everything. They
dock to the list they act on, so the right column stays free for the command panel and
its help for that dialog, or for the preview.

Written 2026-12-19. Part of [sorting-workflow.md](sorting-workflow.md); needed by
stage 6 of [commands.md](commands.md).

## Why

- With context including the mode ([commands.md](commands.md)), `:` during a rename
  should show rename's commands and help page on the right. A centered popup covers
  exactly that place.
- A popup hides the list, and often the file being renamed, along with what is around it.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Docked, not floating | A dialog draws inside or directly below the list it acts on: rename edits the name in its row; multi-rename takes the list's place (its preview of old → new names *is* a list); confirmations take a few rows at the list's bottom | The list stays visible; the right column stays free |
| The right column | Free for the command panel (`:`) or the preview while a dialog is open. The layout manager only knows "who holds the right column" | One rule ([layout.md](layout.md)) |
| Context | Each dialog is a mode for the command panel: its commands and its help topic come first | No dialog needs its own help text |
| Order | Rename (single), then multi-rename, then confirmations and conflicts, then input prompts (new folder, go to) | Rename is the most used and the one the user named |

## Stages

- [x] 1. Single rename in the row (inline edit, the extension kept unselected as now).
      Built: `draw_rename_in_row` (ui/footer.rs): the mark and icon as in the list, the
      input on a lighter ground from where the name starts to the row's end. Falls back
      to the box when the row is out of view or the list is a search's results. Footer:
      enter rename, esc cancel.
- [x] 2. Multi-rename in the list's place; its fields in rows above the old → new list.
      Built: `draw_multi_rename(f, area, docked, app)` fills the active list's rect when
      it is at least `DOCK_W` (90) wide, else it is centered over everything as before.
      The preview gives way while renaming several (`LayoutInput::renaming`): the old →
      new names need the room; the command panel still comes. Assumption: the fields stay
      in a column left of the names rather than rows above them; at 90+ columns side by
      side reads better, and stacking would push the names below the fold.
- [x] 3. Confirmations and conflicts as a few rows at the list's bottom.
      Built: confirmations were already one line in the footer. `docked_bottom`
      (ui/dialogs.rs) puts "names taken" and "quit while working" at the bottom of the
      list's column (over the selection box, when one shows) across its width; a list
      too narrow for them falls back to centered (answers "narrow terminals" for these).
- [x] 4. Input prompts (new folder, go to, bookmark name) the same way.
      Built: `draw_input` gets the list's column; the prompt spans it, three rows, at the
      top or the bottom, whichever is away from the cursor. Not done: while the jump
      list asks for a new folder's name (`F7`) the jump panel hides (it is drawn from
      `Mode::History`; the list waits in `jump_parked`).
- [x] 5. Each one as a context for the command panel.
      Built with [commands.md](commands.md) stage 6: `F1` in a dialog parks it
      (`App::mode_parked`) and opens the panel with its keys and help page first.

## Open questions

- **Rename by date / by place** (`rename.rs`): their options take room. Docked under
  the list, or in the right column as the dialog's own panel?
- **Narrow terminals:** under 80 columns there is no right column. Do dialogs still dock,
  or fall back to centered popups?
- **Mouse:** clicking outside a docked dialog: cancel, or move focus and keep it open?
