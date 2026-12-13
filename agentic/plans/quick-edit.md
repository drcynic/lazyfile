# Plan: quick edit in the preview

Goal: fix a line in a README, a JSON value, a YAML key, without leaving lazyfile and
without nano. Not an editor: small edits to small text files, safely.

Written 2026-12-13 from the user's note. Stage 1 built.

## Decisions (proposed)

| Topic | Decision | Why |
|---|---|---|
| Entering | `→` on a file reads it (as now); `→` again in reading mode starts editing at the top line shown. `E` (or `Enter` while reading) also works. Only text files that are valid UTF-8 and at most 1 MB (config `edit_max_bytes`) | "Another cursor right"; the size limit keeps it quick and keeps whole-file buffers cheap |
| Buffer | Our own small editor: lines as `Vec<String>`, cursor(s), undo stack. No editor crate | `tui-textarea` has no syntax highlighting and one cursor; what's wanted is small enough to own |
| Highlighting | The preview's syntect highlighter, per line, re-highlighting from the edited line down (cached parse state per line) | Same colors as the preview; edits stay fast |
| Changed lines | A bar in the left margin: green for added, peach for changed; a red marker between lines where lines were removed. Compared with the file as loaded | The user's "border indications"; shows what saving would change |
| Saving | `Ctrl+S` saves; `Esc` leaves (asks Save / Discard / Keep editing when changed). Before saving: the file must be unchanged on disk (size + mtime as loaded), else refuse and offer to reload or save as a copy | Never overwrite someone else's change |
| File safety | The old content goes to the journal (as a copy in lazyfile's state folder) **before** writing; the write is to a temp file next to it, then a rename (permissions kept). `U` undoes a save like any operation | The file safety rules: journaled, undoable, atomic |
| Line endings | Keep what the file has (LF or CRLF), its trailing newline or lack of it, and a BOM | A quick edit must not rewrite the whole file |
| Keys | Arrows, Home/End, PgUp/PgDn, Ctrl+←→ by word, Shift+arrows select, Ctrl+C/X/V (clipboard via `wl-copy`/`xclip` when there, else internal), Ctrl+Z / Ctrl+Shift+Z, Ctrl+A | What everyone expects from a text field; no modes |
| Selecting | Konsole takes `Shift+←→` (switch tab) and `Ctrl+Shift+←→` (move tab), so selection can't rely on them. Instead: **mouse** (click places the cursor, drag selects, double-click selects a word); `Shift+↑↓` (works in Konsole) and `Alt+Shift+←→↑↓` select by character / line; `Shift+Home/End` to line start/end; `Ctrl+L` selects the line (again: the next one too); `Ctrl+A` all; `Ctrl+D` the word. `Shift+←→` still work in terminals that pass them through | The user: Shift+←/→ switch tabs in Konsole. Mouse and word/line keys cover most selections without arrow combos |
| Moving lines | `Alt+↑↓` moves the line (or the selected lines) up or down, as in VS Code | The user's favorite; Konsole leaves Alt+↑↓ to the program |
| Ctrl+D | Selects the word at the cursor; again: the next occurrence too, with a cursor there (multi-cursor typing) | As in VS Code / Sublime |
| Tab | In a Markdown list item: indent / Shift+Tab outdent the item (and its selection). Elsewhere: insert indentation (spaces, as the file uses: detected from its first indented lines) | The user's request; detecting keeps files consistent |
| Find | `Ctrl+F` finds in the file (highlights all, Enter / Shift+Enter next/previous); `/` stays text while editing | `/` must be typeable in an editor |
| Layout | Editing uses the wide reading layout (narrow list); the title says "editing", with "● changed" and the keys | Room for long lines |

## Stages

- [x] 1. Editing core: enter/leave, cursor movement, typing, delete, Enter, highlighted
      lines, changed-line bars, save with the safety checks and journal, undo of a save.
      Built: `src/editor.rs` (`Editor`: lines, cursor, `content()` keeps CRLF / final
      newline / BOM; highlighting with syntect parse states cached per line, redone from
      the edited line; `marks()` by common prefix/suffix; tabs drawn as 4 columns;
      sideways scroll for long lines). `Mode::Edit`; `→` while reading starts it (a search
      is parked). Saving: `Request::Write` → `Planned::Rewrite` checks the stamp, copies
      the old content to `<state>/saved/`, writes a temp file beside and renames it over
      (permissions kept) → `Step::Rewrote`, undone by rewriting from the backup (refused
      when the file changed since). Saved contents are pruned after 30 days.
      Line numbers added (not in the plan). Long lines scroll sideways for now (open
      question below). Mouse does nothing in the editor yet.
      Only `→` starts editing: `E` keeps opening the file in `$EDITOR`. Word movement
      (Ctrl+←→) and indentation detection for Tab are already in.
- [x] 1b. (from testing) Soft wrap by default, `Alt+Z` toggles (session memory, config
      `wrap`, shared with the text preview, which wraps too); wrapped rows break after the last space; ↑↓ move by screen rows.
      From a content search hit the editor starts on the match (if the preview showed
      it) with the preview's view, and marks the searched text (case ignored).
- [x] 2. Selection (mouse, Shift+↑↓, Alt+Shift+arrows, Ctrl+L/A), clipboard, undo/redo
      inside the editor, moving lines with Alt+↑↓.
      Built: `anchor` + cursor; `begin(Edit)` snapshots the lines before an edit (typing
      or deleting in a row is one step, at most 300 steps); Ctrl+C/X copy the line when
      nothing is selected (VS Code); clipboard through arboard, an internal copy when
      there is none, bracketed paste inserted as text; mouse via a per-frame screen map
      (`origin`, `screen`), the wheel scrolls without moving the cursor (`follow`).
      Also: Tab/Shift+Tab indent selected lines (most of stage 4), `‹ ›` marks for cut
      lines when not wrapping (editor and preview).
- [ ] 3. (parked for later, 2026-12-13) Ctrl+D word selection and multiple cursors.
- [ ] 4. Markdown list indent with Tab / Shift+Tab; indentation detection.
- [x] 5. Find in file (Ctrl+F).
      Built: a bar on the last row; finds as you type from where the cursor was, the
      place selected (so typing replaces it, Esc keeps it); `↓`/`Enter` and
      `↑`/`Shift+Enter` step (Shift+Enter often arrives as Enter, hence the arrows);
      starts with the selected text, the first key replaces it; a paste goes into the
      bar. No replace yet.

## Open questions

- ~~Long lines~~: settled, soft wrap by default for every file type, `Alt+Z` toggles.
- Should `Ctrl+S` also leave editing, or stay (save often)? Proposal: stay; `Esc` leaves.
- Open in `$EDITOR` from there (a key that hands the file to the real editor at the
  current line) for when the quick edit isn't enough? Proposal: yes, `Ctrl+E`.
