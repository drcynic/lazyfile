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
| Key | `:` focuses it | First planned as `!`, but that is Shift+1, which goes to space 1 (US and German layouts alike); `$` is Shift+4. `:` is vim's and lf's command key and free. Inside the row `!` is the prefix for the terminal |
| Where | A row above the footer, there from the first `!` until closed | As in the issue: no room taken until wanted |
| Quick commands | Run in the background (`sh -c`, in the shown folder); output in the preview area, scrollable; the exit code shown | The UI never waits; `git status`, `du -sh *`, `ffmpeg …` |
| Interactive programs | Get the whole terminal: lazyfile steps aside as for `$EDITOR`, comes back to the same place | `vim`, `htop`, a shell. Chosen by a prefix (`!htop`) or a key (`Shift+Enter` arrives as Enter in many terminals: `Alt+Enter`) |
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

## Stages

- [ ] 0. Piped list: `… | lazyfile` shows the paths as a list (with `-0`); keys from
      the terminal; `--pick` / `--pick0` print the pick. Works on its own, before the row.
- [x] 1. The row (`:`, Esc leaves it, a second Esc hides it); running in the background
      with output in the preview; interactive programs with the terminal handed over;
      the folder read again after. Also done here: `↑↓` history (this session only),
      `Ctrl+C` stops.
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
