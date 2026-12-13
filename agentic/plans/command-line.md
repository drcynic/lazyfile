# Command line and scripting

Issue #1. A command line like Total Commander's (and yazi's shell command): run a
command in the shown folder without leaving lazyfile. Not an embedded terminal.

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
| Key | `!` focuses it | Not a filter character; the shell key of vim, less and mutt. `~` goes home, a backtick would go into the filter |
| Where | A row above the footer, there from the first `!` until closed | As in the issue: no room taken until wanted |
| Quick commands | Run in the background (`sh -c`, in the shown folder); output in the preview area, scrollable; the exit code shown | The UI never waits; `git status`, `du -sh *`, `ffmpeg …` |
| Interactive programs | Get the whole terminal: lazyfile steps aside as for `$EDITOR`, comes back to the same place | `vim`, `htop`, a shell. Chosen by a prefix (`!` again: `!!htop`) or a key (`Shift+Enter` arrives as Enter in many terminals: `Alt+Enter`) |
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

## Stages

- [ ] 0. Piped list: `… | lazyfile` shows the paths as a list (with `-0`); keys from
      the terminal; `--pick` / `--pick0` print the pick. Works on its own, before the row.
- [ ] 1. The row (`!`, Esc leaves it, a second Esc hides it); running in the background
      with output in the preview; interactive programs with the terminal handed over;
      the folder read again after.
- [ ] 2. The focused name / selection into the command; history with `↑↓`, saved.
- [ ] 3. `Tab` completes paths; the row remembered between runs; a running command can
      be stopped (`Ctrl+C`); output that is all paths can be opened as a list.

## Open questions

- A long piped list (`find /` with millions of lines): show it as it streams in, like
  the search, or wait for the end? (Streaming, probably: the search already does.)
- With a piped list, is `←` back to normal browsing, and can one come back to the list?
- Should `--pick` also work with `--cwd-file`, or are they exclusive?

- Output of a long-running command: stream it into the preview as it comes, or show it
  when done? (Streaming is nicer for `ffmpeg`; it needs a reader thread per command.)
- Several commands at once, or one at a time?
- Environment variables for the command (`$LF_SELECTION`, like yazi's `$@`)?
