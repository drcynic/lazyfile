# Keys

Two key schemes (and a variant); `keys` in the config picks one. The arrows, `Enter`,
`Space`, the Ctrl keys and Total Commander's F2/F5/F6/F7/F8 work in both. The footer and
the command panel (`:`, also `?` and `F1`) show the keys of the scheme in use, with your
own bindings. How the schemes differ: [Keys: vim or commander](../README.md#keys-vim-or-commander).

- **`commander`** (the default): plain keys go into the quick filter, commands are
  Shift+letter.
- **`vim`**: `h j k l` move, `/` filters, commands are plain letters, except what changes
  files (`D` `M` `C` `R` `N` `T` keep Shift).
- **`vim-direct`**: as `vim`, with those on plain letters too.

## Every key

The table writes the commands as in the `commander` scheme (`S`, `M`, `R`, …); with the
`vim` keys they need no Shift (`s`, …) except what changes files, `/` starts the filter,
`.` toggles hidden files.

| Keys | Action |
|---|---|
| *type* | Quick filter |
| `↑ ↓ PgUp PgDn Home End` | Move (with a filter: between matches) |
| `Enter` | Open folder / open file with its default app |
| `Backspace` | Parent folder (with a filter: delete its last character first) |
| `←` `→` | `←` goes to the parent folder; `→` enters the focused folder, or on a file starts [reading](preview.md#reading-a-file) it (it never opens a file) |
| `~` | Home folder |
| `Alt+←` `Alt+→` | Back / forward in the folders visited (passing through quickly doesn't count; jumps always do) |
| `` ` `` | The [jump list](../README.md#jump-list): where you are, your bookmarks, the drives, the recent folders. Typing filters, `1…9` go to a bookmark, `↑↓` shows each folder in the list at once, `Enter` stays there, `→` / `←` go into a folder and back out, `F7` makes one, `Ctrl+→` opens it as the other list, `Esc` goes back where you were |
| `/` `Ctrl+F` | Search below this folder |
| `:` | [Command line](#command-line): lazyfile commands, `:!cmd` shell commands |
| `G` `Ctrl+L` | Go to a path (Tab completes) |
| `Space` `Insert` | Select and move down |
| `Shift+↑↓` `Shift+PgUp/PgDn` `Shift+Home/End` | Extend the selection from the row you started on; started on a selected row, they unselect instead |
| `A` | Select all matches (again: none) |
| `:invert_selection` | Invert the selection among the rows shown (a key of your own: [below](#your-own-keys)) |
| `Esc` | Clear the filter, then the selection, then back to one panel |
| `M` `F6` | Move: the selection (else the focused item) to a folder you pick in the [jump list](../README.md#jump-list); a selection made in another folder comes here; with [two panels](panels.md#two-panels): to the other list |
| `C` `F5` | Copy, the same way |
| `Ctrl+←` `Ctrl+→` | One list: two panels, the focused folder (on a file: where they were last) the other list on that side. Two panels: the folder goes the way the arrow points: toward the other list, the focused folder (on a file: this folder) opens there; toward this list, the other list's folder opens here. The active list stays active |
| `Tab` | [Two panels](panels.md#two-panels): the focused folder (on a file: this one) as a second list on the right, this one active on the left; with two: switch lists |
| `Ctrl+X` (two panels) | Swap the sides of the two lists; the active one stays active |
| `Shift+1…9` | Go to [bookmark](../README.md#jump-list) 1…9, its own folder. `keyboard_layout` in the config says which characters Shift+digit makes on your keyboard |
| `-` (vim) | The folder before, and again back (as `cd -`) |
| `W` | [Bookmark](../README.md#jump-list) the focused folder (on a file: this folder), at the end, without a number |
| `R` `F2` | Rename: the name is edited in its row (several items: the rename dialog) |
| `N` `F7` | New folder (`a/b/c` makes nested folders). With a selection: a folder here, the selected items moved into it (named as their names begin; one undo) |
| `T` | New file |
| `D` `Del` `F8` | To the trash; the next item in the direction you were moving gets the focus (the one above after moving up), as in a photo app |
| `Shift+Del` | Delete for good (asks) |
| `U` `Ctrl+Z` | Undo |
| `Y` `Ctrl+Y` | Redo |
| `E` | Edit in `$EDITOR` |
| `O` | Open with the default app |
| `P` | Copy the paths to the clipboard |
| `Ctrl+C` | Copy the files to the clipboard (paste into any app); while copying: cancel |
| `Ctrl+V` | Paste files from the clipboard here |
| `Ctrl+G` | Drag the files into other apps from a small window (ripdrag / dragon-drop; on Windows built in) |
| `S` `I` | Sort by name / date / size / type; invert. By name: folders first, `file2` before `file10`, and names starting with `_` `!` `-` (punctuation) before digits, digits before letters |
| `H` | Show / hide hidden files |
| `Ctrl+R` | Reload |
| `Q` `Ctrl+Q` `F10` | Quit |

## Your own keys

Any action can get keys of your own in the config. The built-in keys keep working
beside them; `unbind` takes built-in keys away.

```toml
unbind = ["D"]                 # D no longer trashes
[bindings]
trash = "x"
rename = ["F2", "ctrl-e"]      # several keys
filter = "f"
bookmark_1 = "alt-1"
```

Keys are written `x`, `X` (Shift+x), `ctrl-x`, `alt-x`, `shift-x`, `F1`…`F12`, `enter`,
`esc`, `tab`, `shift-tab`, `space`, `backspace`, `del`, `ins`, `left`, `right`, `up`, `down`, `home`,
`end`, `pgup`, `pgdn`. A key you bind wins over what it did before. Mistakes (an unknown
action or key, a key bound twice, a key that had another action) are shown at start;
the command panel shows your bindings with the keys of each command. They work in the list and while reading
a file (not in the dialogs, the search or quick edit).

## Every action

Each action is also a command: `:trash`, `:hidden`, `:new_folder`.

| Action | commander | vim | |
|---|---|---|---|
| `up` | `up` | `k` | Move up |
| `down` | `down` | `j` | Move down |
| `parent` | `left` | `h` | Parent folder |
| `enter` | `right` | `l` | Into the folder, or read the file |
| `open` | `enter` | `enter` | Open the folder, or the file with its app |
| `top` | `home` | `gg` | First row |
| `bottom` | `end` | `G` | Last row |
| `page_up` | `pgup` | `pgup` | A page up |
| `page_down` | `pgdn` | `pgdn` | A page down |
| `half_page_up` | | `ctrl-u` | Half a page up |
| `half_page_down` | | `ctrl-d` | Half a page down |
| `home_folder` | `~` | `~` | Home folder |
| `back` | `alt-left` | `H` | Back through the folders visited |
| `forward` | `alt-right` | `L` | Forward through the folders visited |
| `jump` | | | The jump list: bookmarks, drives, recent folders (its key: the one above `Tab` on your layout) |
| `filter` |  | `/` | Start typing into the quick filter |
| `search` | `ctrl-f` | `ctrl-f` | Search below this folder |
| `goto` | `G` | `ctrl-l` | Go to a path |
| `command_line` | `:` | `:` | Command line |
| `help` | `?` | `?` | The command panel, which is the help (also `F1`) |
| `bookmark_1` … `bookmark_9` | | | Go to bookmark 1 … 9 (`Shift+1…9` in both schemes) |
| `bookmark` | `W` | `W` | Bookmark the focused folder (on a file: this folder) |
| `select` | `space` | `space` | Toggle select and move down |
| `select_all` | `A` | `a` | Select all matches (again: none) |
| `invert_selection` | | | Invert the selection here: selected rows (of the matches) unselected, the others selected; elsewhere it stays |
| `collect` | | | Add the selection (or a search's hits, or the command output's paths) to the [collection](../README.md#collections) |
| `collection` | | | Open the collection |
| `uncollect` | `X` | `X` | Take the selection (or the focused row) out of the collection: the files stay |
| `replace_collection` | | | Replace the collection with the selection (or a search's hits), after a question (`U` brings the old list back); the files stay |
| `collect_copies` | | | The collection becomes the focused file and its copies elsewhere, after a question: to sort out which to keep |
| `collect_missing` | | | Two panels: the files below this folder whose content is nowhere below the other one become the collection, after a question; renamed ones count as there |
| `drop_collection` | | | Empty the collection, after a question (its file to the trash: `U` brings it back); the files stay |
| `move` | `M` | `M` | Move: pick where in the jump list (to the other of two panels; here what is selected elsewhere) |
| `copy` | `C` | `C` | Copy: pick where in the jump list (to the other of two panels; here what is selected elsewhere) |
| `rename` | `R` | `R` | Rename |
| `new_folder` | `N` | `N` | New folder |
| `new_file` | `T` | `T` | New file |
| `trash` | `D` | `D` | Move to the trash |
| `delete` | `shift-del` | `shift-del` | Delete for good (asks) |
| `undo` | `U` | `u` | Undo |
| `redo` | `Y` | `y` | Redo |
| `edit` | `E` | `e` | Edit in the external editor |
| `open_external` | `O` | `o` | Open with the default app |
| `copy_paths` | `P` | `p` | Copy the paths to the clipboard |
| `clipboard_copy` | `ctrl-c` | `ctrl-c` | Copy the files to the clipboard |
| `clipboard_paste` | `ctrl-v` | `ctrl-v` | Paste files from the clipboard here |
| `drag` | `ctrl-g` | `ctrl-g` | Drag the files into other apps |
| `hidden` | `H` | `.` | Show / hide hidden files |
| `sort` | `S` | `s` | Sort by name / date / size / type |
| `invert` | `I` | `i` | Invert the sort |
| `reload` | `ctrl-r` | `ctrl-r` | Reload |
| `wrap` | `alt-z` | `w` | Long lines wrap in the preview |
| `two_panels` | `tab` | `tab` | Two panels (the focused folder on the right); with two: switch lists |
| `panel` | `ctrl-left` | `ctrl-left` | Two panels; with two: the folder goes left (the focused one, or the other list's) |
| `swap_panel` | `ctrl-right` | `ctrl-right` | Two panels; with two: the folder goes right (the focused one, or the other list's) |
| `swap_sides` | `ctrl-x` | `ctrl-x` | Two panels: swap their sides (the active list keeps its folder) |
| `quit` | `Q` | `q` | Quit |
| `index_drive` | | | Count this drive in full and keep an index of it ([Folder sizes](../README.md#folder-sizes)) |
| `duplicate` | | | A copy of the focused item beside it, under a name you type |
| `compare` | | | Two panels: compare their folders, or what is selected in them ([Comparing folders](panels.md#comparing-folders)) |
| `config` | | | Open the config file in quick edit; made with every default, commented, when there's none |
| `config_reset` | | | The config file back to the defaults (`u` brings the old one back) |
| `snapshot` | | | A snapshot of the selection (or the focused folder), written into the shown folder ([Snapshots](panels.md#snapshots)) |
| `find_duplicates` | | | Files with the same content in the focused folder (or this one): groups, in the command output ([Preview](preview.md)) |
| `journal` | | | What lazyfile did to files: every operation, each path (from → to), how it ended, the newest last, in the command output |
| `zip` | | | The selection (files and folders) into one new zip, named as you say, where `C` would copy; `Enter` keeps the originals, `Ctrl+T` moves them to the trash ([Zip](../README.md#zipping)) |
| `zip_each` | | | Each folder into its own zip beside it (checked); asks: `Enter` keeps the folders, `t` moves them to the trash ([Zip](../README.md#zipping)) |
| `extract` | | | Unpack each archive beside it (zip, tar, tar.gz); asks: `Enter` keeps the archives, `t` moves them to the trash ([Archives](../README.md#archives)). Also `:unpack` |
| `chmod` | | | Change permissions of the selection: `644`, `+x`, `g-w`, `a+rX`; `-R` everything inside ([Permissions](../README.md#permissions)) |

## Command line

`:` opens a command line above the footer, as in vim and ranger. It runs lazyfile's own
commands, and after `!` shell commands.

**lazyfile commands.** Every action in the [table above](#your-own-keys) is a command
of the same name: `:trash`, `:hidden`, `:new_folder`. `:` opens the command panel in the
right column (with two panels too). Before you type, it lists **recent**: the last command
you ran, then the ones you run most, the more recent the more they count (kept between
runs), then **here**: those that fit what is focused or selected (`zip_each` on a
folder, `extract` on an archive, `compare` with two panels), then every command by area
(moving, places, selection, files, archives, two panels, drives, view, reading, mouse),
each with its keys and what it does, and the keys that are no command (`esc`, the mouse,
reading a file). So the panel is also the help. Typing filters it, best match first;
among commands that match alike (`c`: all that start with it), the recent ones lead,
in the order above. Its **help** section has short pages for what needs
more than a row: `→` (or `Enter`, or a click) opens one in the panel, `↑↓` scroll it, `←`
goes back. They are the files in [`docs/help/`](help/): [two panels](help/two-panels.md),
[the jump list](help/jump-list.md), [archives](help/archives.md),
[renaming](help/renaming.md), [comparing and syncing](help/compare.md),
[snapshots](help/snapshots.md). **`F1` in a mode** (the jump list, a search, renaming,
quick edit, comparing, a prompt) opens the panel with that mode's keys and its page first;
`Esc` goes back to the mode as it was. `?` does the same where it would mean nothing typed:
in the jump list and the filter, in compare, in an empty search, and in name prompts on
Windows (it stays a character in search patterns, shell commands, quick edit, and in file
names on Linux and macOS, where names may hold it). While you type, it lists the matching
commands (`nf` finds `new_folder`), then the notes that say what you typed (`eject`);
`↑↓` choose, `Tab` completes, `Enter` runs the chosen one; the box at the bottom of the panel
says in full what it does, its keys and its arguments. A click on a command runs it (one
taking arguments is typed, to add them); the wheel scrolls the list. On an
empty line, `↓` chooses from that list (the last used is first: `:` `↓` `Enter` runs it
again) and `↑` goes back through the lines you ran (kept between runs). Some
commands take arguments:

| Command | Does |
|---------|------|
| `:sort name` / `date` / `size` / `type` | Sort by that (without: the next) |
| `:goto PATH`, `:cd PATH` | Go to a folder, or to a file's folder (relative, `~`) |
| `:filter TEXT` | Filter the list |

Other names: `:q` quits, `:mkdir` and `:touch` make a folder and a file. Arguments with
spaces go in quotes (`:cd "My Pictures"`). A mistake keeps the line for fixing.

**Shell commands.** `:!du -sh *` (or `!` in the vim scheme where `!` isn't `Shift+1`,
which opens the line with `!` typed) runs the command in the shown folder (the prompt shows which), in the
background. Its output fills the preview area, widened as for reading a file (the wheel
or `PgUp`/`PgDn` scroll it; long lines run past the edge, marked `›`, `Alt+Z` wraps
them), the row shows how it went (`✓`, or the exit code), and the folder is read again
afterwards. `Ctrl+C` stops a running one. For programs that need the whole terminal
(`vim`, `htop`, a shell), run them with `Alt+Enter`: lazyfile steps aside and comes back
when the program ends. A shell command runs with `$SHELL -c` (else `sh -c`; on Windows
`cmd /C`) and gets no input: a command that asks a question gets no answer.

`↑↓` on an empty line bring back earlier lines. `Esc` goes back to the list (the row
stays while a shell command's output is there; `:` returns to it); `Esc` again hides
the row.

**Shell commands bypass lazyfile's journal: `U` can't undo what they do.**

## Mouse

| | |
|---|---|
| wheel | Scroll (the focused item stays; the next key brings it back into view) |
| click | Focus; double click opens; on a row of the selection box: go there |
| Ctrl+click, right click | Toggle selection |
| Shift+click | Select a range |
| click on the narrow list (two panels) | Switch to it; the wheel scrolls it |
| click on a row of the jump list (`` ` ``) | Go there (as `Enter` on it) |
