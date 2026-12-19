# Command line and scripting

Issue #1. A command line like Total Commander's (and yazi's shell command): run a
command in the shown folder without leaving lazyfile. Not an embedded terminal.

**Changed 2026-12-13:** `:` is lazyfile's own command line first (named commands, as in
vim, ranger and helix); shell commands are `:!cmd`. The user: named commands may matter
more than shell commands, and rare actions (snapshot, compare, verify, zip) need a home
that isn't a key. See [Named commands](#named-commands).

Around it, lazyfile joins up with other commands in both directions: a list of paths
piped in becomes a list to work on (Total Commander's "Feed to listbox"), and a pick
made in lazyfile can be printed for the next command.

```sh
find . -name '*.mp4' -mtime -30 | lazyfile   # a list to work on
git diff --name-only main | lazyfile
vim $(lazyfile --pick)                       # choose files, Enter prints them
```

The other half of the issue, leaving lazyfile in its last folder, is done:
`--cwd-file` and the shell functions in the README.

## Decisions

| Topic | Decision | Why |
|-------|----------|-----|
| What it is | One input row that runs a command in the shown folder | Covers most of the need; a real terminal emulator inside a panel (pty, escape codes, resizing) is a project of its own. Revisit only if stage 1 shows it's missing |
| Key | `:` focuses it; `!` (vim scheme) opens it with `!` typed, as in ranger | `:` is vim's, ranger's and lf's command key. In the commander scheme `!` is Shift+1 (space 1), so there it is `:` then `!` |
| Shell commands | A line starting with `!` runs in the shell (`:!du -sh *`); every other line is a lazyfile command | vim's `:!`; one row for both, no second prefix to learn. Costs shell users one key |
| Where | A row above the footer, there from the first `!` until closed | As in the issue: no room taken until wanted |
| Quick commands | Run in the background (`sh -c`, in the shown folder); output in the preview area, scrollable; the exit code shown | The UI never waits; `git status`, `du -sh *`, `ffmpeg …` |
| Interactive programs | Get the whole terminal: lazyfile steps aside as for `$EDITOR`, comes back to the same place | `vim`, `htop`, a shell. Chosen with `Alt+Enter` (`Shift+Enter` arrives as Enter in many terminals). Was also a leading `!`; that now means "shell" (2026-12-13) |
| Output view | Shown in the preview area while the row has the focus; `Esc` back to the list brings the preview back, `:` the output | The preview follows the focus, as everywhere else |
| Stopping | `Ctrl+C` sends SIGTERM to the command's process group (it runs in its own) | Stops what the shell started too, not only the shell |
| After a command | The folder is read again; what changed flashes | As after any operation |
| Selection | A key inserts the focused name or the selection (quoted), as `Ctrl+Enter` in Total Commander | `mogrify -resize 50% ` + the selection |
| History | `↑↓` in the row; kept between runs in the state folder | Commands are repeated |
| File safety | Commands bypass the journal: `U` can't undo them. The README and the row's first use say so | No pretending: wrapping arbitrary commands to make them undoable isn't possible |
| Shell | `$SHELL -c` where set, else `sh -c`; Windows: `cmd /C` | Aliases and syntax the user knows |
| Piped list | When stdin isn't a terminal, read one path per line (`-0`: NUL-separated, for `find -print0`) and show it as the search's hit list: dim folder, name, size, date, the stats sidebar, `S` to sort | The list exists already; every action (preview, selection, `M`/`C`, trash, undo, `→` to the file's folder) works on it unchanged |
| Keys with stdin piped | Read keys from the terminal itself (`/dev/tty`), as fzf does | crossterm does this when stdin isn't a tty; to be verified |
| Relative paths | Taken relative to the folder lazyfile was started in; paths that don't exist are skipped, counted in the border | `find .` and `git diff --name-only` print relative paths |
| `--pick` | Enter prints the selection (else the focused item), one path per line, and quits; Esc quits printing nothing (exit code 1). `--pick0`: NUL-separated. The screen is drawn on the terminal, not stdout | `$(…)` and `xargs` take stdout; the UI must not end up in it |
| Command output as a list | If every output line of a `!` command is an existing path, offer the result as a list (a key in the output view), not only as text | `!rg -l TODO` straight into a list, without a pipe |

## Named commands

Decided 2026-12-13.

- **Names.** The action names of `[bindings]` (`keymap::ACTIONS`): every key has a
  command, every command can get a key. Commands that have no key are only here:
  `snapshot`, `compare`, `verify`, `zip`, ….
- **Arguments.** After the name, as words: `:sort size`, `:snapshot ~/snapshots`,
  `:filter *.jpg`, `:cd ~/Pictures`. Quoting as in the shell.
- **The list of matches is the command palette.** While typing a name, the preview area
  lists the matching commands (fuzzy: `snp` finds `snapshot`) with their key and
  description; `↑↓`/`Tab` choose, `Enter` runs. No separate palette, `?` stays help.
  **Superseded 2026-12-19:** the match list grows into the command panel (help, palette
  and context in one); `?` stops opening help. See [commands.md](commands.md).
  After the name, the list shows the command's arguments and their values.
- **Errors.** An unknown command or a wrong argument: a message in the row, the line
  kept for fixing.
- **History.** Shared with shell commands, saved between runs (stage 2).
- **Bindings run command lines.** `"ctrl-e" = ":!code ."`, `"alt-s" = ":sort size"`:
  see [keymap.md](keymap.md).

## Stages

- [ ] 0. Piped list: `… | lazyfile` shows the paths as a list (with `-0`); keys from
      the terminal; `--pick` / `--pick0` print the pick. Works on its own, before the row.
      Partly built (2026-12-19) with [collections.md](collections.md) stage 3: the piped
      paths open as a collection, not as the search's hit list. Not built: `--pick`,
      streaming.
- [x] 1. The row (`:`, Esc leaves it, a second Esc hides it); running in the background
      with output in the preview; interactive programs with the terminal handed over;
      the folder read again after. Also done here: `↑↓` history (this session only),
      `Ctrl+C` stops.
- [x] 1b. Named commands: `:` parses lazyfile commands, `:!` the shell; `!` opens the
      row with `!` (vim scheme); `Alt+Enter` alone hands over the terminal; the list of
      matching commands with keys and descriptions; arguments for the commands that take
      them (`sort`, `cd`, `filter`, `space`); README and help.
      Built: `command::{parse, words, find, matches, usage, naming, ALIASES}`;
      `App::run_named` (an action without arguments does its key, as a binding does:
      `do_target`), `cmd_list` / `cmd_list_shown` / `cmd_output_shown`;
      `ui::draw_command_list`. Aliases `q`, `cd`, `mkdir`, `touch`. The row hides after a
      named command (vim). Not yet: `space N` (`space_1`…`9` exist), arguments for more
      commands, bindings to command lines.
- [ ] 2. The focused name / selection into the command; the history saved between runs.
- [ ] 3. `Tab` completes paths; the row remembered between runs; output that is all paths
      can be opened as a list.

## Open questions

- A long piped list (`find /` with millions of lines): show it as it streams in, like
  the search, or wait for the end? (Streaming, probably: the search already does.)
- With a piped list, is `←` back to normal browsing, and can one come back to the list?
- Should `--pick` also work with `--cwd-file`, or are they exclusive?
- ~~Stream or wait?~~ Streams, line by line (a reader thread for stdout and one for
  stderr). Progress lines that end in `\r` only show when a newline comes.
- ~~Several commands at once?~~ One at a time in the background; `!cmd` works while one
  runs.
- Environment variables for the command (`$LF_SELECTION`, like yazi's `$@`)?
