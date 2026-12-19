# Plan: the command panel (help, palette and context in one)

Goal: one panel to find, learn and run commands. It replaces the help window. It grows
the command line's match list into a full palette. And it brings the "useful here"
hints a tester missed: lazygit's help first shows what matters in the current
context (previewing, renaming, inside an archive…).

Written 2026-12-19. Part of [sorting-workflow.md](sorting-workflow.md); supersedes "No
separate palette, `?` stays help" in [command-line.md](command-line.md#named-commands).

## Why

- A tester much preferred lazygit's contextual help to lazyfile's help window, which is one long
  page of every key.
- In the walkthrough the user couldn't find the unpack commands. With commander as the
  default, commands sit on Shift+letters and are even harder to guess.
- The pieces already exist, apart: the help window (`ui/dialogs.rs`, `HELP`), the
  named commands with their match list (`command.rs`, `ui::draw_command_list`), the
  action list with keys and descriptions (`keymap::ACTIONS`). They should be one list
  shown one way.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| One list of commands | Each command has a name, its key (per scheme, and the config's bindings), a one-line explanation and a `when` condition. `keymap::ACTIONS` grows into it; `HELP` goes | Help, palette and hints can't drift apart if they are the same list |
| One panel | The help window, the palette and the hints are the same panel | One thing to learn |
| Where | The right column, in place of the preview. With two panels it slides over the inactive list (as the jump list does now) | Right is "what and how" ([layout.md](layout.md)) |
| Key | `:` opens it, in both schemes (it already opens the command line in both). `?` and F1 stop opening the help window (one key per command) | The palette *is* the command line's match list, grown |
| On open | A short recent list (commands you ran, by how often and how recently), then the sections | You repeat commands |
| Sections | **Here** first: the commands whose `when` matches. Then by area (navigation, selection, files, view, archives, drives…) | Lazygit's lesson: context first |
| Typing | Filters across all sections into one ranked list, with the same scorer as the folder search ([navigation.md](navigation.md)), by name and explanation. A leading `!` is a shell command, as now | One way of filtering everywhere |
| Rows | Name, key, and a dimmed explanation cut to the width. The focused row shows the explanation in full | Name *and* key *and* what it does: that is what makes help useful |
| Enter | Runs the command on the selection or focus as it was when the panel opened; the panel never moves the focus. Dangerous commands still ask. Arguments are typed after the name, as now (`sort size`) | The panel is a way to *run*, not only to read |
| `when` conditions | A small fixed set of facts: the focused item's type group (archive, image, video, document, folder…), how many are selected, inside an archive, two panels, the mode (normal, renaming, searching, reading, jump list…) | Enough to rank; a general rule language would grow without end |
| Context includes the mode | In a dialog (rename, the jump list, search), `:` opens the panel with that mode's commands and help page first | No dialog needs a help of its own; see [docked-dialogs.md](docked-dialogs.md) |
| Help topics | Rows too, in their own section. `→` opens a short page in the same panel (as drilling into a folder); `←` back. A few topics only at first: sync, snapshots, renaming, archives, the jump list, two panels | Some things need a paragraph, not a row |
| Topic text | One source: `docs/help/*.md`, built in with `include_str!`, drawn with the existing Markdown renderer; the README links to them instead of repeating them | The README and the built-in help can't drift apart |
| Footer | Shrinks to 2 or 3 hints for the context, plus `: commands` | The panel carries the rest |
| Keys never change meaning | Context only ranks and shows; a key does the same everywhere | See [sorting-workflow.md](sorting-workflow.md) |

## Stages

- [x] 1. The command list: `keymap::ACTIONS` gets explanations and `when` conditions
      for every action; every `HELP` row has a home there. Tests: every action has an
      explanation; every key in the help has an action.
      Built: in `keymap.rs`, `Action::area()` (an `Area` per action, in panel order),
      `when()` (a few `When` facts: on a folder, file or archive, selected, selected
      elsewhere, two panels, in an archive, reading) checked against `App::context()`,
      and `extra_keys()` (F keys, `del`, `ctrl-z`…). Help rows that are no command
      (`esc`, mouse, reading keys, `~1.2G`) are `NOTES`, each with its area. The command
      list already uses it: what fits comes after the last used, and rows show the extra
      keys. A test maps every key in `HELP` to an action, an extra key or a note. `HELP`
      itself stays until stage 4. No git condition yet: no command needs it.
- [x] 2. The panel in the right column: sections ("Here" first), rows with name, key and
      explanation, `:` opens it, typing filters (a shared scorer), Enter runs, `!` shell.
      The command row and its output stay as they are.
      Built: `App::cmd_rows()` gives the rows (`CmdRow`: heading, command, note): recent
      (the last 5 used), here (what fits), then each `Area` with its commands and notes
      (one row for the nine bookmarks); typing, the matches, then the notes that say it.
      `cmd_list()` is its commands, what ↑↓ choose from (a command can be in it twice).
      `PanelId::Commands` takes the jump list's column (a little wider: 2/5, 40 to 72),
      in the preview's slot, so it eases in like the jump list. The chosen row wraps its
      explanation in full. `enter`/`open` were dropped from "here": they always fit.
      The shared scorer came with navigation stage 1: `command::matches` ranks with
      `rank::text` (name or alias; what it does at half the weight of letters in order).
- [x] 3. The recent list (saved in the state folder with the command history,
      [command-line.md](command-line.md) stage 2).
      Built: `CmdLine::runs` (`command::Use`: name, count, last run) next to `used`;
      `recent(n, now)` puts the last one run first (`:` `↓` `Enter` repeats it), then by
      `Use::score` = count / (1 + days since the last run). 50 kept, the lightest go. In
      the session as `command_runs`; two lazyfiles merge by the larger count and the
      later time; an old session's `commands` become one run each. Only commands run
      from `:` count, not keys.
- [x] 4. The help window and `?` / F1 go; the footer shrinks; README and CHANGELOG.
      Built: `draw_help` and `HELP` are gone. Assumption (the F1 question): `?` and F1
      stay, but open the command panel (`App::open_help`), choosing from it at once and
      also over a shell command's output. The list's footer: three or four hints for the
      moment (nothing selected: filter, enter, two panels; a selection here: two panels,
      trash, clear; selected elsewhere: move here, copy here, clear; two panels: move,
      copy, switch) and `: commands`. The footers of the dialogs, the search, reading and
      quick edit stay as they are until stage 6.
- [x] 5. Help topics: `docs/help/*.md`, drill in and out, the README linking them.
      Built: `src/help.rs` (`TOPICS`, built in with `include_str!`): two panels, the jump
      list, archives, renaming, comparing and syncing, snapshots. A "help" section after
      "here" (`CmdRow::Topic`); typing matches a topic's name, heading, or (from three
      letters) its text. `cmd_choices()` is what ↑↓ choose from (commands and topics).
      `→`/Enter/a click opens the page in the panel (`CmdLine::topic`), drawn with the
      Markdown renderer, wrapped; `↑↓ PgUp PgDn Home` scroll; `←`/Esc/Backspace back.
      Assumption: the README keeps its full sections (GitHub readers need them) and links
      the pages from the command line section; the pages are short summaries. Sync and
      snapshots got pages; "sync" is in the compare page.
- [x] 6. Modes as context: the jump list, search, rename and quick edit open the panel
      with their commands first (needs [docked-dialogs.md](docked-dialogs.md) for the
      dialogs that are popups now).
      Built: `F1` in a mode (`open_mode_help`) parks the mode with whether the command row
      showed (`App::mode_parked`), and sets `App::mode_help {title, keys, topic}`. The
      panel then starts with a section named for the mode: its keys (`CmdRow::Key`, the
      footer's hints, now `ui::mode_hints`) and its help page as the first choice. `Esc`
      (and `Ctrl+C` on an empty line) bring the mode back as it was; running a command
      leaves it (commands act on the list). `:` itself stays a key the modes type (a
      filter, a name), so F1 is the way in; opening the panel anew clears what was
      parked. The panel replaces the mode while it shows: the jump list hides meanwhile.

## Open questions

- **F1:** keep it as the one exception to "one key per command", since people press it
  for help without thinking? Or is a footer that always says `: commands` enough?
- **Where the typed line lives:** in the panel's title line, or in the command row above
  the footer as now? Probably the panel's title, so the eye stays in one place, with
  the command row only for shell output.
- **Ranking "Here":** by how specific the condition is (an archive beats "any file"),
  or a fixed order per mode?
- **Mouse:** clicking a row runs it, or only focuses it?
