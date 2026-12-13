# Command line

Issue #1. A command line like Total Commander's (and yazi's shell command): run a
command in the shown folder without leaving lazyfile. Not an embedded terminal.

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

## Stages

- [ ] 1. The row (`!`, Esc leaves it, a second Esc hides it); running in the background
      with output in the preview; interactive programs with the terminal handed over;
      the folder read again after.
- [ ] 2. The focused name / selection into the command; history with `↑↓`, saved.
- [ ] 3. `Tab` completes paths; the row remembered between runs; a running command can
      be stopped (`Ctrl+C`).

## Open questions

- Output of a long-running command: stream it into the preview as it comes, or show it
  when done? (Streaming is nicer for `ffmpeg`; it needs a reader thread per command.)
- Several commands at once, or one at a time?
- Environment variables for the command (`$LF_SELECTION`, like yazi's `$@`)?
