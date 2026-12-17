# Changelog

## [Unreleased]

- Small pictures fill the preview: enlarged smoothly, at most 4× (a 512 px CT slice
  on a big screen no longer sits in a corner of it). `preview_enlarge` sets the most:
  `8`, `0` for as far as the preview goes, `1` keeps them at their own size.
- `N` (new folder) with a selection makes the folder here and moves the selected items
  into it, one undo for all of it. The name starts as the selected names begin
  (`2016-11-13 Berlin`), selected, so typing replaces it. An existing folder's name moves
  them into that one. Two items of one name, or a name taken there, are refused before
  anything moves.
- **Fixed: photos and videos copied from an iPhone could be damaged** (shifted bands,
  grey areas), without an error. The cause is a bug in `ifuse` 1.2 when it reads in
  parallel; lazyfile now mounts phones with `ifuse -s`, which avoids it. The originals on
  the phone are fine: copy again what you copied before this version.
- A file that ends before its full size while it's copied stops the copy with an error,
  instead of leaving a shortened copy that counts as done.
- Reading a file wide: `Ctrl+G` (drag), `Ctrl+C`, `P`, `O` and `E` hand it out and keep
  you reading, instead of dropping back to the list first.
- Jump list: while you filter, the folder you're in is listed once. When it's also a
  bookmark or a drive, it shows only in that section (marked `here`), not again on top.
- `Ctrl+E` (eject) keeps the jump list open; the list behind it steps off the drive.
- A drive that can't be ejected because it's in use says by which program (`in use by
  doublecmd: close it there, then eject again`). Otherwise the message is udisks' own
  reason, no longer a fallback's (on btrfs: `Error finding object for block device 0:68`).
- A copy can **resume** (`r` in the "names taken" dialog): into a folder an earlier copy
  left there, it adds only what's missing. Files of the same size and date stay; another
  file in their place goes to the trash and is copied again. The free space and the time
  left count only what's missing; undo takes back what it added.
- `:compare`: while it looks for moved files, the frame says how far it got and the time
  left (`comparing… moved files 40 %  ~12 min left`), as during the walk.
- Copying or moving into a folder you can't write in (a drive mounted read-only, or a new
  drive whose top folder belongs to root) is refused at once, saying why and how to fix
  it, instead of failing at the first file after counting everything. `:zip` and
  `:zip_each` check the same. Before a big copy, the footer says how far the counting got
  (`counting… 12500 items, 3.4G`), and `Ctrl+C` stops it there too.
- Rename dialog: dates and places show as they are read, the rows on screen first (and
  wherever you scroll to), instead of `…` until all are read; the header counts them
  (`reading dates… 1200/9325`). Collisions (` (2)`) are settled once all are in. "Start
  numbers at" no longer shows twice, and the footer's keys are up to date.
- Rename dialog: "ignore case" (`Alt+I`, on by default): Match finds `dsc` and `DSC` alike,
  as text and as regex. A new preset for camera names: regex `(DSC|IMG_)_*(\d+)_*(.*)$`
  into `$T $3 $P ($2)` (`IMG_0381_beach.JPG` → `2015-08-14 beach Kraków, PL (0381).JPG`).
  A regex group that matches nothing no longer leaves a double space in the new name.
- The scrollbars of the list, the search results, the rename dialog and `:compare` can be
  dragged with the mouse, and a click on one jumps there. The cursor stays where it was
  (in `:compare` it moves through the pairs).
- Rename dialog (several items): every name has a checkbox, checked by default. `Tab` into
  the names, then `Space` (or a click on the row) leaves one out: it keeps its name, and
  `$n` counts only the names that are renamed.
- `Shift+PgUp/PgDn` and `Shift+Home/End` extend the selection too, as `Shift+↑↓` do. Started
  on a selected row, they unselect instead, so a run of selected items can be trimmed.
- Rename dialog (several items): plain `↑↓` always go from field to field; earlier renames
  and presets come with `Ctrl+↑↓` (or `Shift+↑↓`), in any field.
- Renaming several files hides the other list while the rename dialog is open (it has no
  part in it); it comes back as it was afterwards.
- The `/` after folder names is shaded like a file's extension.
- Sorting by name puts names starting with punctuation (`_`, `!`, `-`, …) before those
  starting with digits, and digits before letters, as Finder and Explorer do. Before, `_`
  came after the digits (by its character code), so `_important/` landed between
  `3d/` and `Aardbei/`.
- Bookmarks are starting points: picking one (`1`…`9`, `Enter`, `Shift+1`…`9`) always goes
  to its own folder, never to a place inside it you were in last. Drives are places you
  work in: a drive picked in the jump list goes back to where you last were on it, on the
  row you were on, and its row shows where (`→ …/texts/demo reviews/`); picked again while
  on it, it goes to its root. Shortened paths that can't keep both their start and their
  end now show the end.
- Two panels: `Ctrl+←` / `Ctrl+→` send a folder the way the arrow points. Toward the other
  list, the focused folder (on a file: the folder you're in) opens there; toward your own
  list, the other list's folder opens here. Nothing moves and the active list stays
  active, and the list that changed keeps its history: `Tab`, then `Alt+←` brings its
  folder back. (Before, an arrow toward your own list swapped the sides and one on a file
  only explained `M`/`C`.)
- Go to: long paths of bookmarks and recent folders keep their start and drop the middle
  (`Backup/…/texts/demo reviews/` instead of `…ckup/archive/texts/demo reviews/`); a folder
  on a removable drive starts with the drive's name, as in the breadcrumb.
- The list's frame shows how much the selection is: `103 selected · 812.4M` (`≥` while
  folders are still being counted). Items inside a selected folder are counted once.
- A folder selected and something inside it too: the rows inside a selected folder get a
  faint yellow dot before their icon, the frame says `inside selected <folder>/`, and
  selecting there says that actions take the whole folder. Trash asks first ("all of
  <folder> goes") and no longer fails on the item that went with its folder; copy, move and
  zip refuse until one of the two is unselected.
- Prompts (new folder, go to, zip, …) show their keys in their own lower frame, next to the
  field. A narrow prompt leaves out the least important first, then shortens the labels;
  `Enter`, `Esc` and what decides what happens always stay. What doesn't fit goes to the
  footer. The narrow list's free space and `read-only` are in its frame's quiet color.
- Zipping onto a slow drive no longer stalls at 50%: the zip is written to the drive as it
  goes (every 64 MB), so the bar moves at the drive's speed instead of waiting at the end
  for the whole zip to be written out. Reading it back to check it is buffered.
- The narrow list (two panels) shows its drive's free space, or `read-only`, at the bottom
  left of its frame, as the active list does.
- `:zip` asks with the whole path in the field and the name selected: typing replaces the
  name, `→` edits the path, `Tab` completes, `./` counts from the folder shown. When the
  other list is read-only, the folder shown is offered and the prompt says why; the title
  checks the path as you type (no such folder, read-only, the name taken).
- Text fields can hold a selection: typing replaces it, an arrow or `Home`/`End` drops it.
- The footer showed the general hints in the `:zip` prompt, hiding `Ctrl+T`; it shows the
  zip's own now.
- `:zip_each`: each folder into its own zip beside it, checked (was `:zip`, which always
  trashed the folder). It asks first, as `:zip` and `:extract` do: `Enter` keeps the
  originals, only `t` moves them to the trash. `:pack` is now `:zip`; `:unzip` is gone
  (`:extract`, then `t`).
- `:zip` and `:zip_each` update the queue marks as they go: the item being packed
  spins, the rows inside it show what's packed, what's being packed and what waits (they
  stayed "waiting" until the end). Folders go into a zip by name, depth first.
- A list that scrolls shows where its selected rows (yellow) and the focused file's copies
  (teal) are, as braille dots in the column left of its frame (four to a row of the
  screen), in both lists. Nothing shows when the list fits.
- `≡` (the content is elsewhere too) shows on the focused row only; the copy dot after
  the icon is teal (was green: green is the left side in compare).
- `:invert_selection`: the rows shown (the filter's matches) swap, selected ones unselected and
  the others selected; what's selected in other folders stays. No key by default: bind one
  in the config (`[bindings] invert_selection = "alt-i"`).
- The marks of a running copy (the waiting dot, the spinner) sit before the icon, in the
  column between the frame and the icon, in both lists; the names keep their room.
- Copying or moving a selection from several folders (search hits, a collection) asks
  whether to keep their folders: `f` recreates them in the target, starting at the deepest
  folder the items share, and makes missing folders as needed (one undo takes them back too).
  `Enter` puts everything into one folder, as before.
- Inside a folder being copied, the list marks what's copied (no mark), what's being copied (a
  spinner) and what still waits (a dot), like the folder's own row. A folder's items are now
  copied by name.
- Copying with `_` for names the drive can't hold: `Icon\r` next to `Icon_` became `Icon_` and
  the real `Icon_` then failed; the changed name now avoids the source's names too (`Icon_ (2)`).
- Copying onto a FAT or exFAT drive with names it can't hold asks instead of stopping: the
  paths are listed (what can't be seen shown, `Icon\r`), `s` copies the rest, `r` copies
  them with `_`, `l` also collects them, `Esc` copies nothing. A move only offers collecting.
- Collections keep paths whose names end in a carriage return (was: left out, or cut).
- `:compare`: a side on a read-only drive says so in the title, gets nothing proposed towards
  it, and `<` / `>` towards it say why. `]` and `[` list only the rows going to the right or
  to the left (again: both), said in the bottom rule.
- `:compare` takes the selection: one folder selected on each side compares those two
  (`mp3/` against `_mp3/`); else a side with items selected is only those (`mp3 (3
  selected)` in the title). New `compare_skip`: the folders the system keeps on a drive
  (`.Spotlight-V100`, `.Trashes`, `.Trash-*`, `$RECYCLE.BIN`, `System Volume Information`, …)
  are left out by default and counted as skipped.
- Two panels: selected items keep a yellow dot before their icon in the narrow list, so a
  selection made on one side stays in sight while the other is active.
- `:compare`: the line joining a moved row's two halves ends in an arrow at the right half:
  `→` when it became that row (renamed, or moved whole), `⇥` when it went inside it.
- `:compare`: an empty list says why and what `f` would show: `No changed files. f: 2 new,
  15 moved` (was "no differences" while there were some).
- Command panel: among commands that match what's typed alike, the recent ones come first
  (`:c` after `:compare` offers compare first). Before, the table's order decided.
- `:compare` says how far it got and how long it still takes: `comparing by content… 34 %
  ~25 min left` (the two folders' sizes against the bytes passed), and by content, when
  that is more than a minute, `b: by size and date, quicker`. Was only the items counted
  so far. `←` and Backspace go back to the two panels, as `Esc` does.
- While the jump list has the focus, the list's cursor row is faded (a faint bar, its
  text not lifted), so the jump list's cursor is the one the eye finds.
- A drive mounted read-only (a Mac drive on Linux) no longer marks its folders `(writable
  by all)`: the permissions don't decide there. The items aren't marked read-only one by
  one either; the list's frame says `read-only` where the free space goes.
- `:snapshot` takes the selection: one snapshot of the selected items (also from other
  folders), standing in the deepest folder holding them all and named after it. Select on
  a read-only drive, go somewhere writable, `:snapshot`. Before, the selection was ignored.
  In a read-only folder it says so instead of failing with the system's error.
- A copy stopped part way (`Ctrl+C`, or an error) keeps what it copied whole; only the
  file being written goes. It says how much (`Stopped: 31200 files (148.2G) copied so far
  are in …`) and asks: `Enter` keeps it, `t` moves it to the trash; undo removes it too.
  A move to another drive stopped part way removes its partial copy (the originals stay
  untouched). Before, the half-copied folder stayed outside undo.
- A list whose folder disappears (removed, or its drive unplugged) moves up to the nearest
  folder still there, on the row it came from, and says so; `Tab` to it always works.
- A move to another drive shows its progress bar and the time left, as a copy does.
- The trash no longer asks for a folder without a single file below it (hidden files count).
- Preview: "Also in" leaves out copies on an external drive (unless the file is on that drive
  too). Beside the list a video shows its length instead of the seek bar (scrubbing stays
  in the wide view); rows that repeat show once, counted (`4 × pcm_s24be`).
- `:collect_missing` (two panels): the files below this folder whose content is nowhere
  below the other one become the collection; renamed or moved ones count as there (size
  first, then size and date, then content). Copied out of the collection, its rows become
  the copies (to rename and sort them there); `U` brings the originals back.
- The copies of the focused file (and the folders holding them) get a green dot after the
  icon, in both lists; with two panels both folders' files are known to the duplicate index.
- Search: the folders it doesn't read (`search_skip`) are noted as "ignoring some ▴", in the
  color of the other notes beside it (was "skipped ▴" in mauve).
- The search (Ctrl+F) stays open through its commands: `D` asks with the hits on screen and
  the trashed rows go; `M` `C` `U` `Y` `W` act on the hit and come back to the search;
  `E` edits the hit with the search waiting; `N` `T` do nothing there. Only `Esc`, `Enter` on a folder, `G`
  and `Q` leave it. Rows brought back by an undo show again.
- Preview: "Also in" (the copies of a file elsewhere) is a section at the bottom, each copy
  as its folder with its name on the line below; the facts above no longer move when it arrives. `:collect_copies`
  makes the file and its copies the collection.
- `:replace_collection`: the collection becomes the selection (or a search's hits), after a
  question; `U` brings the old list back.
- Jump list: an external drive shows the USB icon in the number column (none when it has
  a number).
- Jump list: `Ctrl+E` ejects a drive (`Del`, the key of deleting, no longer does). The
  footer names only what the focused row has: `del unbookmark` on a bookmark, `ctrl-e
  eject` on a drive.
- Jump list: capitals no longer go into the filter, and `Shift+Q` quits from there.
  `Shift+1`…`9` on the bookmark that has that number takes the number off.
- Two panels: a long folder name in the footer's move and copy hints is shortened in the
  middle (`move → Keep_UB…videos`).
- The path line names an external drive with its icon and label (`D:ESD-USB/`, the label
  shaded); built-in disks keep their letter alone. The collection's row in the jump list
  no longer shows where its file is kept.
- A click on a row of the jump list goes there.
- Folded paths end at one edge again: after the `…` the path fills the row (its folder there
  cut at its start), with no gap (lost when folding stopped cutting folders in two). The collection's rows fold the same way.
- `X` takes the selection (or the focused row) out of the collection (`:uncollect`); the
  footer says so there.
- `:` in the search opens the command line, the search kept on screen (its hits and filter;
  the commands where the preview was): `:collect` adds its hits (or the selected ones) to the
  collection and comes back to it, as `Esc` does. In the text looked for
  inside files and in a regex, `:` is still typed.
- DICOM (medical images) is previewed built in, without an outside program: `.dcm` files
  and any file with `DICM` at byte 128 (as scanners write them, without an extension).
  The picture with the file's own window, the modality and body part, study and series,
  the date, bit depth and compression; never the patient's name or ID. Uncompressed,
  JPEG, JPEG lossless, JPEG 2000, RLE and deflate (not JPEG-LS). A file with several frames
  turns them like a PDF's pages. A DICOM previewer in the config still comes first:
  remove it for the quicker built-in one. Adds about 1.5 MB to the program.
- A folder picked in the jump list starts on its top row, not on the row you were on there
  long ago; `Shift+1…9`, `←` and `Esc` still come back to that row.
- The tab at the start of the path line (a bookmark or drive) ends in a shaded `/`, like
  every folder after it.
- `:zip`: the selection, files and folders together, into one new zip (checked like
  `:zip_each`), named as you say, where `C` would copy; `Enter` keeps the originals,
  `Ctrl+T` moves them to the trash once the zip is checked. `U` undoes it.
- The jump list no longer opens with a row for the folder you are in: no row is focused
  until you move or type (`↑` back to the top, `Esc` or `` ` `` return to that state).
- The path line names a Windows drive by its letter alone (`C:`, not `C: Windows`); the
  jump list still shows the volume name.
- The git status (branch, changes) sits at the right end of the list's top line, apart from
  the path.
- A bookmark picked in the jump list (`Enter` or its digit) goes to its own folder;
  `Shift+1…9` in the list still go back to where you were inside it. Looking through the
  jump list no longer changes that place.
- `:journal`: what lazyfile did to files, read from its journal: each operation with its time,
  every path (from → to; undos say what came back from the trash), and how it ended, a
  failed step and why included.
- A new folder named like `TestFolder/B` makes only the folders missing on the way (it said
  "TestFolder exists" before); they are one step for undo. `F7` in the jump list takes such
  a path too.
- `?` opens the help where typing it would mean nothing: the jump list and the filter,
  compare, an empty search or command line, and name prompts on Windows. It is still typed
  in search patterns, shell commands, quick edit and (on Linux and macOS) file names.
- File icons are colored by family: media pink, text green, code blue, archives orange,
  documents red. Within a family the shade says what it is: video and sound strong, photos
  medium, GIFs and drawings light; compiled code strong, scripts medium, shell and markup
  light; prose strong, data medium, settings and logs light.
- Wrapped text in the preview (Markdown too) scrolls by the rows you see, not by lines: a
  long paragraph no longer jumps by its whole height.
- Going into a folder in the jump list (`→`): the folder is the heading, the search row
  under it, and its subfolders hang from it on tree lines, the cursor on the first one (`↑`
  picks the folder itself). The focused row has an orange mark and says how many folders
  `→` would show.
- The jump list ("Go to"): an orange frame while it has the focus, a search row with what you
  type, and an empty line before each section. It matches folders by their name only, so
  every row it keeps shows the letters you typed (a match in the folders above, hidden
  behind `~`, no longer counts; the current folder goes too when it doesn't match).
- The command panel: one line per command, and a box at its bottom with the chosen
  command's full description, keys and arguments (the list no longer shifts while you move).
  Names show the `:` you type them after. It scrolls before the chosen row reaches an
  edge, has a scrollbar, scrolls with the wheel, and `↑` at the top stays there. The file
  list's frame fades while the panel has the focus.
- `… | lazyfile` (with `-0` for NUL-separated paths) adds the paths piped in to the
  collection and starts there.
- The collection: one lasting set of paths from anywhere. `:collect` adds the selection (or
  a search's hits, or the paths in the command output, like `:find_duplicates`'s groups);
  `:collection` (or its row at the top of the jump list) opens it like a folder, titled
  "≡ Collection", each row shown as its path, acting on the real files; the command panel
  lists its commands there. Leaving it, `Esc` and quitting keep it;
  `:drop_collection` empties it after a question (`U` brings it back). `←` goes back to the
  folder it was opened from. `M` / `C` go to the other list (or ask where); `M` takes the
  moved rows out (undo brings them back), while files moved any other way stay listed at
  their new paths. `:uncollect` takes rows out without touching the files. Any
  `.collection` file opens like a folder.
- `:find_duplicates` lists the groups of files with the same content in a folder, checked in
  the background.
- Copies elsewhere: when a previewed file's content is in another folder too, the preview
  says "Also in …" and its row gets a `≡`. Files you preview, copy or move are hashed in
  the background (never over a network); `duplicates = false` turns it off.
- `F1` in the jump list, a search, renaming, quick edit, comparing or a prompt opens the
  command panel with that mode's keys and help page first; `Esc` goes back to it.
- Prompts (new folder, new file, go to, a bookmark's name) dock across the list, at its top
  or bottom, away from the cursor.
- The "names taken" and "quit while working" questions dock at the bottom of the list
  instead of floating in the middle of the screen.
- The rename dialog for several items takes the list's place instead of covering the screen.
- Renaming one item edits the name right in its row: the list around it stays visible.
- In the jump list `→` goes into the folder under the cursor (its subfolders; `←` back out)
  and `F7` / `Ctrl+N` makes a folder there. Opening a folder as the other list moved from
  `→` to `Ctrl+→`.
- `M` / `C` with one panel open the jump list to pick where: "Move photo.jpg to", a few letters
  of the folder's name, `Enter` (or a bookmark's digit). A selection made in another folder
  still comes here, and with two panels they still go to the other list.
- The jump list opens in a column on the left (the lists move right, the preview stays while
  there is room), titled "Go to" (with two panels: which list it acts for). Typing finds
  folders you never visited too, under "found", from the folder index.
- A folder index: lazyfile walks the folders below your home and bookmarks in the background
  (names and dates only, kept in the state folder), so the jump list can find folders you
  never visited. `folder_index = false` turns it off; `folder_index_skip` lists folder names
  it never walks into.
- Help topics in the command panel: short pages on two panels, the jump list, archives,
  renaming, comparing and syncing, and snapshots. `→` opens one, `←` goes back. Typing finds
  them by name or by what they say.
- The help window is gone: the command panel is the help. `?` and `F1` open it, choosing from
  it at once. The footer shows only a few hints for the moment and `: commands`.
- The command panel's recent list ranks commands by how often and how recently you ran them
  (the last one stays first, to run it again), kept between runs.
- Tab: in the list that becomes the other one, the fading size and date columns no longer cut
  the names short until the end of the transition; they give way to the names instead.
- No more torn frames during transitions in terminals that support synchronized output
  (WezTerm, kitty, Ghostty, foot, iTerm2, Alacritty, recent Windows Terminal): each frame is
  shown only once it is complete. Other terminals ignore it.
- `:` opens a command panel in the right column, also with two panels: the commands you ran
  last, then those that fit what is focused or selected (`zip_each` on a folder, `extract` on an
  archive, `compare` with two panels), then every command by area with its keys and what it
  does, and the keys that are no command (`esc`, the mouse, reading a file). Typing filters
  it, notes included; the chosen command says in full what it does. Rows show the F keys
  too (`copy  C F5`).
- When a path is too long for the list's title, going into or out of a folder slides the shown
  part of it along with the list, instead of jumping; the folder entered or left pops in or
  out whole.
- On `Tab` the frames fade between the active color and the quiet one (and the bookmark tab in
  the title with them) instead of switching at once; leaving a file being read brings the
  list's frame back up the same way.
- Columns fade in and out with the room a list has (size and date, the size bar) instead of
  popping, as panels move or the window is resized. On narrow lists, notes like `(empty)` go
  before names get short, and the bottom rule drops the sort and similar before the position.
- **Which list is active is easier to see** with two panels: the other list's cursor bar is
  only a faint trace, and the active cursor row's text and columns are brighter on its bar.
- Fixed: `Tab` between two panels showed the other list's rows fading out in the column that
  became active (the folder transition played, as if going into another folder).
- **Panels ease into place** whenever the layout changes, not only when opening two panels
  or pressing Tab: the jump list, reading a file, the search's sidebar, the selection box
  and closing two panels too. A new panel grows out of the edge beside it; the jump list
  takes the preview's place without popping. It takes 1.5 times `transition_ms` (150 ms by
  default); `transitions = false` turns it off.
- `Tab`: the list that becomes the other one changes gradually: its sizes and dates (with their
  shading) stay in place and fade into the row's own background before they no longer fit,
  notes like `(empty)` and the cursor mark fade out, and it keeps its scroll position.

- **`commander` is the default key scheme** (typing filters, commands on Shift+letter).
  If you used the old default, put `keys = "vim"` in the config to keep the vim keys.
- Dates are shaded more for recent changes: the folder's newest date is brighter, and
  minutes, hours and days apart differ more clearly than months and years apart (the
  newest is still the brightest and the oldest the dimmest, per folder).

- `Tab` opens two panels on the sides they had when they were last closed (also after a
  restart), not always with the other list on the right.

- **Selection box** below the active list, while something selected is out of sight (in a
  folder no list on screen shows): `Selection`, the count and the total size in its
  frame, then each item with its folder, or each folder with its count when they don't
  all fit (8 rows at most). Click a row to go there. Where you selected, the list is the
  selection and the box stays away.

- **No sidebar, no spaces.** The list, two panels and the preview take the whole width.
  The drives are in the jump list (with their free space, colored as it runs low); `Del`
  on a drive there ejects it, and a message says when one is plugged in. The free space
  of the drive you're on stays on the bottom of the list's frame. The spaces picker
  (`Shift+Tab`) is gone, and so are the drives' borrowed numbers and the folders that
  became spaces by themselves. `W` bookmarks the focused folder (at the end, without a
  number). While searching, the sidebar still shows the search's filters and the
  selection. In key bindings `pin` is now `bookmark` and `history` is now `jump` (the old
  names still work); `spaces` is gone. `spaces_recent` in the config is ignored.

- `LAZYFILE_KEYLOG=<file>` writes every key event as the terminal sends it to that file,
  for finding out what a keyboard layout or terminal really sends (dead keys, AltGr,
  Shift+digit). Off unless set.

- **`Shift+1`…`9` go to a bookmark** in both key schemes (back to where you were inside it;
  again: to its own folder). Nothing moves or copies on a digit any more: sending the
  selection into a space or a drive (`Shift+digit` in the vim scheme, `Ctrl+Shift` /
  `Alt+Shift+digit`, the spaces picker's `m`/`c`) is gone, with its question and the
  flying label; use two panels. Digits alone do nothing in the vim scheme. In key
  bindings, `space_1`…`space_9` are now `bookmark_1`…`bookmark_9` (the old names still work).

- `-` (vim scheme) goes back to the folder you were in before, and again back (as `cd -`).

- **Jump list** (`` ` ``, the key above Tab): where you are, your **bookmarks**, the drives
  and the recent folders, in a column on the right (where the preview was), beside one list or both of
  two panels. Typing filters, `1`…`9` go to a
  bookmark (back to where you were in it), `→` opens a folder as the other list. Bookmarks
  are yours only: `Insert` adds the folder under the cursor, `Shift+1`…`9` gives it a
  number, `Shift+↑↓` reorders, `F2` names it, `Del` removes it (`Ctrl+Z` brings it back).
  The first start reads your spaces once: pinned ones become bookmarks with their
  numbers, the others go into the history. Replaces the `Alt+↓` history list (typed paths
  work there as before).
  A doubled backtick (a dead key on US-International, pressed twice) counts as one press;
  `` ` `` then Space works too.
  The key follows `keyboard_layout`: the key above Tab, `^` on a German layout, `§` on a
  Swiss one, `²` on a French one.

- `M` and `C` with nothing to bring here no longer open a list to pick where the items
  go: use two panels (`Tab`).

- Copying out of archives: items selected inside a zip, tar or tar.gz (folders too)
  copy like any files (`C`, into the other panel, `Shift+1…9` into a space) and are
  unpacked there; the archive stays as it is. Names that would land outside (`..`,
  absolute paths, drive letters) are refused before anything is written, the unpacked
  size must fit, and a file that holds more than the archive says stops it. Dates are
  kept; links inside aren't made (the message counts them). `U` undoes it. Moving out
  and changing anything inside still say they come later.

- `:extract` (also `:unpack`) unpacks the archive (or each selected one) beside itself:
  one folder at its top comes out as it is (`photos.zip` → `photos/`), several items go
  into a folder named after the archive (`pack.tar.gz` → `pack/`). It asks first:
  `Enter` keeps the archive, `t` moves it to the trash (the way back from `:zip_each`).
  `U` undoes it.

- Windows: the drive letters (`C:`, `D:`, USB sticks, card readers with a card in) are
  listed under **Drives**, with their label and free space, and borrow a space number
  like a stick (going up with the letters: `C:` 8, `D:` 9); built-in disks without the
  stick's icon. Moving between two drives is known to be a copy, and copying onto a
  FAT32 or exFAT stick gets the same checks as on Linux. Built-in disks are never
  ejected; ejecting a stick from lazyfile isn't possible on Windows yet. Network drives
  aren't listed.

- The preview of a binary file shows 16 bytes a row when the pane is wide enough (8
  before), and the first 1 KB instead of 512 bytes.

- Comparing folders: the list fills in as the pairs are found, instead of a counter
  until the end.

- Comparing folders finds moved files. A file only on one side that is on the other
  side under another path (same size, then the same contents) is linked to it: a teal
  arrow points up or down to the other half (`↗` `↘` `↖` `↙`), the facts say where it is,
  and the bottom rule counts them (`↘ 3 moved`). A folder that moved is one link, with
  how many of its files went there (`312 of 412`). `f` can list only what moved. Moved
  rows are no longer proposed for copying, which made duplicates. On a moved row a
  line joins it to its other half (tinted), `Tab` jumps there and back, and the side
  pane previews the file (or, for a probable move, what differs). `>` and `<` sync a
  moved file or folder by moving it on one side to where the other side has it, not by
  copying; undone with the rest of the sync. A rename in the same folder is one row,
  the two names side by side with `≈` between them.
- While a slow previewer makes the next picture, the one before stays in place (for at
  most 0.6 s) instead of the panel going empty, so holding `j` through a series of pictures
  doesn't blink.
- `Ctrl+N` and `Ctrl+P` go to the next and previous match wherever `↓` `↑` do while
  typing: the quick filter, the search, the command line, finding in a file
  being read (as in vim's completion, fzf and the shell). A binding of them in the config
  still wins in the list.
- `Tab` opens two panels: the focused folder (on a file: this folder) as a second list
  on the right; this one stays on the left, active. With two it switches lists, as before. The
  spaces picker moved to `Shift+Tab` (also with one list); in a config, `shift-tab` is
  a key, and `two_panels` the action for `Tab`.

- Reading a file, `/` finds in it: the first match as you type, `↓↑` the next and the
  one before, then `n` `N` (`F3`). Matches are marked, the one shown on a tinted line,
  and each is a tick in the scrollbar. A content search's preview gets the same ticks.

- Reading an image, `↑` `↓` go to the previous / next file (as `Shift+↑↓` do): there is
  nothing to scroll. PDFs still turn pages, videos still step.

- `W` on a folder makes that folder a space (on a file: the folder you're in, as before),
  and the message names it.

- Two panels: files selected on one side and copied (`C`) or moved (`M`) from the
  other now come into the list you're in, as the footer says (`copy here`). They used to
  go to the other list, which is where they came from.

- Fixed (Windows): folder sizes were sometimes counted again although nothing in the
  folder had changed. A folder's date in its parent's listing can lag behind the real
  one; lazyfile now reads the folder's own date.

- Fixed: the rename dialog said "exists" when a new name only changed the letter case
  (Windows, macOS). Where case counts (Linux), a file of that name is another file, and
  renaming over it is now refused there too, not just warned about.

- Fixed (Windows): pasting into quick edit gave each line the indentation of the one
  before, so the text stepped to the right. The terminal types a paste in as keys there;
  lazyfile now takes such a run as one paste, which also keeps a paste in the list from
  running commands letter by letter.

- `Shift+1…9` (commander: `Ctrl+Shift+1…9`) asks before sending files into a space:
  `y`/`Enter` sends, `a` sends and stops asking until lazyfile quits.
- **The vim keys put what changes files on Shift**: `D` trash, `M` move, `C` copy,
  `R` rename, `N` new folder, `T` new file (as in the commander keys). A plain `d` slipped
  in too easily; alone it now only says that it needs Shift. Moving, selecting, sorting,
  `u` undo and the rest stay plain letters. `keys = "vim-direct"` keeps the plain letters
  for those six too.

- Windows: `Ctrl+G` drags files into other apps (a browser upload, Explorer, a mail)
  from a small window, made with the PowerShell every Windows has: nothing to install.
  It opens under the mouse, in lazyfile's colors, and lists the files with their icons.
  It takes many files at once, where pasting into a browser often takes only the first.
- Without the focus, the frames go quiet gray, the cursor row faint and the rest a
  little muted (like an inactive window), and the footer
  says `not focused`, so it shows at a glance whether keys go to it. Needs a terminal
  that reports focus (Windows Terminal, WezTerm, kitty, …); others always look focused.
- In the search, `Ctrl+G` (drag), `Ctrl+C` (copy the files) and `P` (copy the paths)
  take the selected hits, from any folders, or else the focused one, and the search
  stays open. `P` used to close the search and copy only the focused hit.
- Fixed: an HTML file with text like Japanese right after a tag stopped every preview
  after it. A preview that fails now says so in its facts, and the next ones still come.
- Windows: a drive's root is titled `C:/`, not `c://`.
- Windows: a folder given on the command line, the quick editor and snapshots use
  plain paths (`C:\Users\…`), not the `\\?\C:\Users\…` form, which showed in the title.
- Windows: a link Windows doesn't let anyone list, like `C:\Programme` (German Windows'
  compatibility link to `C:\Program Files`), opens where it leads instead of showing
  "Access is denied".
- Long paths in the search results are shortened between whole folders
  (`project/build/…/licenses/EULA.pdf`), never in the middle of a folder name.
- The list says what's unusual about permissions, for you: `(read-only)`, `(no access)`,
  `(executable)`, and in peach `(set-uid)`, `(set-gid)`, `(writable by all)`. The
  preview shows the whole mode and the owner when it isn't you. `permission_marks =
  false` turns the words off.
- `:chmod` changes permissions of the selection (`644`, `+x`, `g-w`, `-R a+rX`),
  undoably; it asks first with `-R` and before taking your own access away.

## [0.1.0] - 2026-12-15

The first release. A keyboard-driven file manager for the terminal: one calm list with a
sidebar and a preview. It's built so you can't lose files: everything is undoable (also
after a restart), deleting goes to the trash, and slow drives never freeze the list.

The manual, with every key and setting, is the [README](https://github.com/pixtur/lazyfile#readme).

**Highlights**

- **Undo for everything.** Moves, renames, copies and trash are journaled before they
  run. Overwritten files go to the trash, and moves to another drive are copied and
  checked first.
- **Search below the folder as you type.** Plain text, fuzzy, regex or gitignore
  patterns, up to millions of paths, also inside files.
- **Renaming many files** with a live preview: by date taken (`$T`), by place taken
  (`$P`, offline), numbers, regex, and presets.
- **Previews** of images, video, PDF, documents and archives in the terminal's own
  graphics, plus quick edit for text files.
- **Two key schemes:** `vim` (the default) or `commander` (Total Commander's keys).

**Everything in this version:**

### The list

- One panel with a sidebar and a preview; two key schemes: `vim` (the default: `hjkl`,
  `ctrl-d`/`ctrl-u` half pages, `1`…`9` go to a space, `Shift+1`…`9` send the selection
  into it) and `commander` (typing filters, commands on Shift, Total Commander's
  F-keys).
- A calm list: names tinted by kind, extensions and dates shaded (dates by age within
  the folder), sizes coloured by magnitude with a faint bar, `(empty)` and `(no files)`
  folders, new and changed files flash. Hidden files shown by default.
- Folder sizes counted in the background and cached; folders read in the background, so
  a slow drive never freezes the list.
- Git status: changed, staged, untracked and conflicting files marked, ignored ones
  labelled, the branch in the title.
- Spaces: up to nine folders you work in, made by use; drives (USB sticks, SD cards,
  iPhones over `ifuse`) beside them with their free space, ejectable.
- History of visited folders (`Alt+←` `Alt+→`, the `Alt+↓` list), kept between runs
  with the rest of the session.
- Two panels: two real lists side by side, `Tab` switches, `Ctrl+X` swaps the sides.
- Moving into and out of folders slides (`transitions = false` turns it off).

### File operations

- Move, copy, rename, new folder and file, duplicate, trash, delete, zip; to the other
  list, a space, a drive or a typed path (with completion).
- Selection first: actions apply to the selection, which may span folders.
- `m`/`c` with the selection here and the cursor on a folder offer that folder first
  (`m` `Enter` moves the selection into it).
- Everything is journaled before it runs and undoable, also after a restart; overwritten
  files go to the trash; moves to another drive are copied, checked, then trashed.
- Copies run in the background with a progress bar, the time left and marks on the
  items in the queue; quick operations don't wait behind a long copy; quitting while
  something runs asks first.
- Checks before writing: free space, FAT32/exFAT limits, read-only drives.
- A keyboard guard holds back a second weighty command pressed too fast after another
  (`keyboard_guard_ms`).

### Renaming

- Several items: a dialog with every new name shown live: match (text or regex),
  numbers, `$T` when a photo or video was taken, `$P` where (offline, from a built-in
  list of cities), plain letters (`Kraków` → `Krakow`).
- Earlier renames and presets with `↑`; or all names in `$EDITOR`, one per line.

### Search

- `Ctrl+F` (vim) or `/` (commander): everything below the folder, as you type: plain
  text, fuzzy or regex, gitignore-style patterns (`*.jpg`, `build/`), words after `|`
  hide what they match. Up to 2 million paths, matched without holding up typing.
- Search inside files; a summary of the hits (counts, sizes, extensions) to filter by.
- Drive indexes for big, slow drives: sizes and searches at once, from the last count.

### Preview

- Text with syntax highlighting (TOML included), Markdown and documents (HTML, Word,
  OpenDocument, PowerPoint, Excel, EPUB, RTF) read like a page.
- Images in the terminal's own graphics (kitty, sixel, iTerm2; Konsole directly) with
  EXIF facts and where they were taken (from a built-in list of cities), turned
  upright; HEIC/HEIF and JPEG 2000; PDF pages; video frames with a seek bar; archives
  and folders with their contents, extensions and a size histogram.
- Previewers: outside programs named in the config preview what lazyfile doesn't know.
- Quick edit: `→` on a text file edits it in place, with find, selection, undo and
  safe saving.

### Comparing and snapshots

- `:compare` compares the two lists' folders all the way down, by content or by size
  and date, shows what differs inside two files, and syncs chosen rows as one undoable
  batch.
- Archives (zip, tar, tar.gz) and snapshots open like folders; `:snapshot` writes a
  folder's names, sizes, dates and checksums (ncdu's format) to compare against later.

### Everything else

- A command line (`:`) for every action, with arguments, completion and history; `:!`
  runs shell commands.
- Key bindings of your own in the config; `:config` opens the config, made with every
  default and commented.
- `--cwd-file` lets your shell follow lazyfile's last folder.
- Security: no shell between file names and programs, lazyfile's temporary files in a
  private folder, repositories from elsewhere can't run programs through git, previews
  read local files only and outside tools are stopped after 10 s.
- Packages: a Nix flake, AUR recipes.
