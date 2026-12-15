# Changelog

## [Unreleased]

First version.

- After moving or trashing many files, the cursor goes to the next item still there,
  instead of keeping its row (and landing further down the list).
- Rename dialog: a "plain letters" switch (`Alt+A`) writes accented letters plain
  (`Kraków` → `Krakow`); the date-and-place preset keeps the camera's number
  (`2015-08-14 Kraków, PL (0381).JPG`).
- Typing in the search stays quick in big lists (a million files): matching runs in
  slices of a few milliseconds between keys, the old hits shown until the new ones are
  ready.
- The rename dialog stays quick with many files: the shown rows are made at once, all
  names (collisions, numbering) in the background; folders are listed once instead of
  asking the disk about every new name (slow on a phone).
- The rename dialog remembers the renames you ran (the last 20, between runs): `↑` in
  "Rename to" brings them back, then a few presets (by date, date and place, numbered,
  spaces to underscores).
- Items in a running operation are marked in the lists: a dot while they wait, a spinner
  while they're worked on.
- Long file operations show the time left (`~20 min left`) in the footer instead of the
  item being copied, once there's a rate to go by.
- Tab with a snapshot or archive in the other list no longer says it "is gone".
- A phone plugged in again after it was unplugged while lazyfile wasn't running shows up
  again: the dead mount left behind is unmounted and the phone mounted anew.
- TOML files (config.toml, Cargo.toml, Cargo.lock, …) are highlighted in the preview and
  in quick edit.
- Previewers: outside programs named in the config (`[[previewers]]`) preview files
  by name or content, before the built-in previews (DICOM through DCMTK, RAW through
  exiftool, …); no shell, a time limit, outputs kept per file.
- JPEG 2000 images (`.jp2`, `.j2k`, `.jpx`, …) preview like other images; big ones are
  decoded at a reduced resolution.
- The symlink icon is a level chain (it leaned, like a faux italic).
- Quick edit through a symlink edits the file it leads to: changes made to it
  elsewhere are noticed before saving, and the link stays a link.
- Memory: at most four archive listings are kept (each can hold millions of
  entries); before, every archive browsed stayed in memory until quitting.
- Previews: an outside tool (ffmpeg, pdftoppm, …) that takes longer than 10 s is
  stopped, so one file can't hold up every preview after it.
- Snapshots are read up to 256 MB (a bigger JSON file isn't read whole into memory
  just to preview it).
- File safety: a move to another drive checks the copy (names and sizes) before the
  original goes to the trash; copying a folder into a link that leads inside it is
  refused.
- Security: lazyfile's own temporary files (archive entries unpacked for a look,
  video frames, PDF pages, HEIF images, the list for renaming in an editor) go into a
  private folder, not a shared /tmp another user could put files or links into first;
  archive entry names with `\` or `:` are refused (they'd leave the folder on Windows).
- Security, Windows: opening a file and the external editor no longer go through
  `cmd.exe`, which ran commands hidden in a file name (`a&calc.txt`).
- Security: the video preview reads local files only (ffmpeg doesn't fetch what a
  playlist names).
- Security: in a repository from elsewhere, the git status no longer runs programs its
  config names (`core.fsmonitor`, clean and process filters); submodules aren't entered.
- The history list (`Alt+↓`) open: the list's frame is muted, as while picking a space.
- The folder history keeps 300 folders, and several lazyfiles quitting merge theirs
  (and their command-line histories) instead of the last one replacing the others'.
- Archives and snapshots that open as folders have a `/` after their name (mauve), and
  say what they are where the name doesn't: `(snapshot)`, `(zip)` for `.nupkg`, `.jar`;
  `Ctrl+←`/`Ctrl+→` on one opens it as the other list.
- Git-ignored folders say `(ignored)`, also inside ignored folders (files only where
  the ignoring starts); dimmed only there (inside, the title says `· ignored`).
- Two panels: the other list drawn like the list (icons, folder and file colors,
  extensions shaded), a little dimmer; extensions shaded in names cut short too.
- Two panels: `Ctrl+←`/`Ctrl+→` on a file no longer moves it to the other list (too
  easy to press by accident); `m` does.
- `:config` opens the config file (made with every default, commented, when there's
  none); `:config_reset` writes the defaults over it (undoable).
- Snapshots: a file's preview shows its checksum.
- Into and out of folders: the new list slides in, the old one fades out
  (`transitions = false` turns it off).
- Snapshots: `:snapshot` (or `lazyfile snapshot FOLDER [-o FILE]` without the screen)
  writes a folder's names, sizes, dates and checksums (ncdu's JSON format); a snapshot
  opens like an archive and compares against a live folder, checksums standing in for
  the contents.
- Windows builds work again (a stray line in `.cargo/config.toml` broke them).
- A keyboard guard: two different weighty commands (trash, move, copy, undo, redo)
  within half a second, the second is held back with a note (`keyboard_guard_ms`).
- Folder and archive previews: file extensions shaded, as in the list.
- Shortened names and paths (list, search, compare, the other panel): the characters
  before the `…` fade towards it, so the cut is easy to spot.
- Git status in the list: marks for changed, staged, untracked and conflicting files,
  folders marked when something below changed, ignored items dimmed, the branch (and
  ahead / behind) in the title (`git = false` turns it off).
- A faint bar beside each size in the list, against the biggest item in the folder
  (`size_bars = false` turns it off).
- Previews of documents, read like Markdown: HTML, Word (`.docx`), OpenDocument
  (`.odt`, `.ods`, `.odp`), PowerPoint (`.pptx`), Excel (`.xlsx`), EPUB and RTF:
  headings, lists, tables, links, bold and italic, with a word count (#13).
- vim keys: `w` wraps long lines (as `Alt+Z`), `W` makes a space or pins it (as in the
  commander keys). The compare view: reading a file on one side only, the arrows and
  `PgUp`/`PgDn` scroll its preview.
- Compare view: a line changed on both sides shows its changed words marked, both
  versions starting at the first change when it's past the edge; `w` wraps long lines.
  A braille line shows where in a file the changes are.
  The differences of the next pairs are worked out ahead, so moving on doesn't flicker;
  what `f` lists is kept between runs.
  The mouse wheel moves through the pairs (or scrolls the differences); a click focuses one.
- `:`: `↓` on an empty line chooses from the list (`:` `↓` `Enter` runs the last command
  again); a click on a listed command runs it; `↑` goes back through the lines run, also
  past ones that name a command, and the history is kept between runs.
- `:` lists the commands run last first (kept between runs), then those without a key,
  then the rest.
- Started without a folder, lazyfile opens where it was left last time. `start_in =
  "here"` in the config opens the shell's current folder instead.
- `:compare` (two panels): the two folders compared, all the way down, in a view of its
  own: what's only on one side, newer, different or the same; dates ignored on request;
  tolerant of FAT's 2 s steps and time-zone hours. Two equal halves with the names on
  both sides (faintly where a copy would go), state and direction in one mark (`≠▶`).
  What differs inside two files: text line by line, other files byte by byte in hex.
  By content (the start): files of the same size are read and the bytes decide; the
  dates only tell which way. `b` switches to quick (by size and date, nothing read).
  `Shift+Q` quits from it, as from the list; `Ctrl+X` swaps the sides;
  `f` cycles what's listed (changed + new, all, changed); folders first.
  `F5` compares again (the list's `d` and `r` mean nothing here).
  Syncing, like a selection: each row has a direction (the newer one, or the one only
  there, goes across); `Space` and `a` choose rows, `>` `<` set a direction; what a chosen row would replace is crossed out; `c` arms
  it (nothing chosen: all) and asks once; then the
  chosen rows are copied their way as one undoable batch (replaced files to the trash,
  nothing changed since the comparison overwritten) and compared again; `u` undoes it. A file on one side only is
  previewed in the side pane as in the list.
- After trashing or moving away the focused item, the focus goes on in the direction
  you were browsing: the item above after moving up, below after moving down.
- The list's bottom left shows the free space of the drive the folder is on, also the
  system drive, colored as it runs low. Free space reads in whole units from 10 on
  (`463G free`, also in the sidebar), with a decimal below (`1.4G`).
- Rename by date and place: `code` in the Place format is the country's ISO code
  (`city, code`: "Potsdam, DE").
- Stepping through pictures no longer flickers in terminals with directly placed kitty
  graphics (Konsole): the next picture is placed before the old one is removed, and the
  old one stays while the next preview is on its way.
- The size histogram (folder preview, search) has four times the resolution: each row
  (a factor of ten) holds four thin braille bars, one per dot row, for quarter steps
  (×1, ×1.8, ×3.2, ×5.6).
- A label whose state just changed lights up, the same way everywhere (orange, fading
  back): the order (`S`, `I`, `:sort`), hidden files shown (`H`/`.`, with the count),
  the search's text/fuzzy/regex, quick edit's wrap, the undo hint after an operation.
- Image previews are turned upright as the photo's EXIF orientation says (iPhone
  portraits were shown lying on their side).
- HEIC/HEIF previews (iPhone photos), through `heif-dec`/`heif-convert` or ImageMagick.
- Two panels: `Ctrl+X` swaps their sides (`swap_sides`); the active list keeps its
  folder, cursor and selection.
- The help (`?`) shows every key: two panels, reading a file, eject, typed paths, the
  commands without a key. It takes as many columns as the screen needs, and the vim
  scheme's keys are shown without Shift in every row (some rows kept their capitals).
- iPhones and iPads plugged in over USB show up as drives: mounted with `ifuse` when
  trusted, unmounted when unplugged or ejected (`mount_phones`). Their folders are
  counted like a stick's (sizes, `(no files)`).
- Archives open like folders: `Enter`/`→` on a zip, tar or tar.gz goes in, with the
  list, filter, sort, selection, history and the preview of files inside. Read-only
  for now.
- The session is kept between runs (`session.json`, written on quit): hidden files
  shown, the sort, line wrap, the history of visited folders and the two panels.
- Two panels replace the target panel (#21): two real lists side by side, the active
  one wide. `Tab` switches (each list keeps its own folder, cursor, filter and
  history), `M`/`C` go to the other list, `Shift+Tab` opens the spaces picker, `Esc`
  goes back to one panel. The sidebar and the preview narrow to 70%. `Ctrl+←`/`Ctrl+→`
  put the other list on that side without changing the active one. The divider
  slides when switching and opening, and the sizes and dates fade across with it.
- `:duplicate` copies the focused item beside it under a name you type (undoable;
  never overwrites).
- Search: after `S` the order in the bottom border ("by size") lights up and fades.
- Search: what's hidden no longer takes a row above the hits. The total in the bottom
  border opens a list under the hits (counts per word, a click shows them again).
- Move and copy to a typed path, as with F6 in Total Commander: in the list `M`/`C`
  open, `..`, `../archive`, `~/Pictures` or `sub/dir` is where it goes, `Tab` completes
  folder names, and a new last folder is made first.
- Moving a folder to the trash asks first, even a single one in view. The question
  offers "don't ask again" (`a`), which sets `confirm_trash = "multiple"` in the config;
  `"always"` asks for every item.
- Search: `search_skip` in the config names the folders the search never reads
  (default `.git` and `node_modules`, as before); the hidden row says when it skipped
  one.
- Fixed: the search crashed on a long file name in a deep folder (folding the path).
- Search: long paths fold in the middle (start, `…`, end with the name) instead of
  losing their start; the preview shows the focused hit's whole folder (its `/` shaded).
- Search: `search_hide` in the config hides folders in every search (`obj/`
  everywhere, `~/.claude/` there), shown in the hidden row with counts and as a total
  in the bottom border; a click shows them for that search.
- Search: words after `|` hide what they match (`*.obj | build/ bin/`), with a row
  above the hits showing how many each hides; click one to bring them back.
- Search patterns work as in `.gitignore` and Total Commander: `*.obj` matches whole
  names (before: anywhere in the path, `*` crossing folders), `assets*/*.obj` a file in
  a folder, `**` any number of folders, a leading `/` anchors, a trailing `/` means
  folders.
- Renaming by place: `$P` (`Alt+P`) is where the photo or video was taken, looked up
  offline in a built-in list of cities (GeoNames, about 400 KB). A Place row sets how
  it's written (`city`, `city, country`, …); files without a position get none.
- Folders made in this session come first in the list of where to move or copy to
  (and in the history list).
- Drive indexes: an index left unfinished (lazyfile closed during `:index_drive`) is
  filled in by itself the next time, reading only the folders it lacks. The preview
  shows how far a drive's index is, and folders the count stopped inside show their
  extension and size charts from what the index has.
- Quitting while a copy (or anything else) runs opens a popup: wait until it's done and
  then quit, stop it and quit, or keep working. Before, it stopped the copy at once.
- The progress of a running copy shows as a bar of braille dots, with `ctrl-c stop`
  beside it (clickable). The target panel has a `×` to close it.
- New folders and files, renames, and moves on the same drive happen at once, even while
  a long copy runs, unless they touch what the copy touches (they waited behind it, so
  pressing `n` again made a second request that failed with "exists").
- Fixed: the footer flickered during copies, switching between the item's name and
  none, and the target panel was read again over and over.
- Renaming by date: `$T` in the multi-rename dialog (`Alt+T` puts it in) is when the
  photo or video was taken (EXIF, or the creation time inside MP4/MOV files; else the
  file date, shaded). A Date row sets the format (`YYYY-MM-DD hhmmss`, `YYYY-MM`, …);
  equal dates get ` (2)`, ` (3)`.
- Read-only drives say so in the sidebar instead of their free space, and changes on
  them (rename, trash, move, …) are refused at once with a message naming the drive.
- Copying or moving several items: each shows up in the target panel (or the list,
  when it's the destination) as soon as it's done, with the landing glow, not all at
  the end.
- `:zip` packs folders into zips beside them, reads each zip back to check it, then
  moves the folder to the trash. Undoable.
- A folder on a drive shows the drive's name as a tab at the start of the path, as
  spaces do (`Backup ▸ photos/2026`), instead of where it's mounted.
- Drive index (`index = ["Backup*"]`): for big, slow drives lazyfile keeps a list of
  every folder and file on this computer; next time, folder sizes and stats show at once
  (marked `~`, with the index's age) while counting confirms them. `:index_drive` starts
  one for the drive you're on and counts the whole drive in the background. The search
  on such a drive shows results from the index at once, corrected by the listing.
- Folders are read in the background: on a slow drive (a big folder on exFAT, a
  network share) the list says "reading…" and lazyfile stays responsive instead of
  freezing until the folder is read.
- Leaving a folder next to big folders is quick on exFAT drives: the check that marks
  empty folders `(empty)` runs in the background (it took most of a second per big
  folder) and the mark follows a moment after the list.
- A folder still being counted shows what is known so far (`~421.9G`): at first the
  sum of its subfolders already counted, then the running total, instead of `…`.
- Two key schemes: `keys = "vim"`, the default, or `"commander"` (typing filters,
  commands on Shift, as in Total Commander). Vim: `h` `j` `k` `l` move, `gg` `G`, `J` `K`
  extend the selection, `H` `L` history back and forward, `/` starts the quick filter
  (Enter opens the match, Esc clears it); commands are plain letters (`r` rename, `d` trash, …,
  `.` hidden files, `1`…`9` spaces), and the footer and help show them.
- Key bindings in the config: `[bindings]` gives any action keys of your own
  (`trash = "x"`, `rename = ["F2", "ctrl-e"]`), `unbind` takes built-in keys away; mistakes
  are shown at start, the help lists your bindings. The README lists every action.
- The list's frame is muted while the spaces picker has the focus.
- The undo hint in the footer counts the steps back (`u undo (3): …`) and lights up for a
  moment after each operation.
- Help: the history keys (`Alt+←` `Alt+→` `Alt+↓`); the key column fits its longest key.
- `editor = "external"`: `→` on a file being read opens your editor instead of quick
  edit; `editor_command` sets the editor (else `$VISUAL`, `$EDITOR`). `E` is shown in the
  footer while reading.
- Packaging: CI on Linux, macOS and Windows; a Nix flake (`nix run github:pixtur/lazyfile`);
  AUR recipes (`lazyfile`, `lazyfile-bin`, `lazyfile-git`) in `packaging/`.
- Command line (`:`), as in vim and ranger: every action is a command (`:trash`,
  `:hidden`), some take arguments (`:sort size`, `:cd ~/Pictures`, `:filter jpg`); while
  typing, the matching commands are listed with their keys (`↑↓` choose, `Tab` completes).
  `:!cmd` (or `!` in the vim scheme) runs a shell command in the shown folder; its output
  in the preview area, widened (wheel, `PgUp`/`PgDn`, `Alt+Z` wraps), the folder in the
  prompt, the folder read again after, `↑↓` for earlier lines, `Ctrl+C` stops it.
  `Alt+Enter` hands the terminal over (vim, htop, a shell). Shell commands can't be
  undone.
- `--cwd-file FILE`: on quit, lazyfile writes its last folder there; with the shell
  functions in the README, your shell is in that folder after quitting.
- README: highlights and screenshots; `scripts/demo.sh` builds a demo folder with
  placeholder files for screenshots.
- Fix: in the search list, a shortened path ("…/folder/name") underlined its matches one
  character too early; the focused row's slashes were nearly invisible.
- Searching inside files: the searched text is underlined in peach in the preview, too.
- The list's bottom border says "by name" ("by date", …) instead of just the key.
- Fix: trashing a trash folder (a drive's `.Trash-1000`) is refused up front with a
  clear message instead of failing halfway through a batch.
- Long messages wrap (up to six lines) instead of being cut off; trash errors read plainly.
- Three panels: spaces and selection, folder list, preview.
- Quick filter by typing (non-matching rows fade), commands on Shift, Total Commander
  F-keys as aliases.
- Selection kept across folders, yellow frame and dots.
- Move, copy, rename, new folder/file, trash, delete; name clash dialog.
- Undo and redo for every operation, kept across restarts; a journal of all operations.
- Spaces: up to nine folders you work in, like tabs that remember where you were. They come
  from use (move/copy targets, new folders, `W`). `Shift+1…9` or `Tab` + digit goes there;
  `Ctrl+Shift+1…9` (or `Alt+Shift+1…9`) moves the selection, or the focused item, there and
  it flies into the space; `Tab` `m`/`c` + digit moves/copies. The path starts at the
  active space. In the picker `Shift+↑↓` reorders, `x` removes, `u` undoes that.
- Multi-rename dialog (Figma style) and renaming in `$EDITOR`.
- Recursive fuzzy search with `/`.
- Folder sizes in the background, cached.
- Preview: text with highlighting, images with EXIF, PDF pages, video frames, folders.
- Dates fade with age; new and changed files flash.
- Calm list: gray names tinted by kind, dimmer extensions and dates, sizes with one
  decimal, colored by magnitude (or exact bytes, digits shaded by place), folder sizes in parentheses, full dates.
- Sizes in the preview, sidebar and search summary use the same units as the list
  (powers of 1000, one decimal): `105.0M` everywhere, no longer `100M` (MiB) beside it.
- The list's title shows the space as a tab (its name dark on lavender, a pointed end)
  instead of its number; the space's row in the sidebar is joined to the list by a line.
- `M`/`C` with nothing to bring here (the selection is in this folder, or nothing is
  selected) ask where to: the history and the spaces, typing filters, the list shows
  each target, `Enter` moves or copies there and brings you back.
- History: `Alt+←`/`Alt+→` go back and forward through the folders visited (passing
  through quickly, under 0.7 s, doesn't count); `Alt+↓` lists them in place of the
  sidebar, one row each (the path, ending in the folder), `↑↓` shows each folder in the list right away, typing filters (matches underlined), `Enter` stays,
  `Esc` goes back.
- Gaps between space numbers stay: a slot you emptied (removing or moving a space) isn't
  filled by spaces that come from use, only by `W` (the lowest free number) or moving a
  space there.
- `H` in the search shows or hides hidden files without leaving it.
- Video preview: no "Duration" row, the seek bar shows it.
- Small files' size reads "102 bytes" instead of "102 (102 bytes)".
- Folder preview: "Total 105.0M in 8 files below" and "Directly 2 folders"
  (was "Folders"/"Files", which read like a contradiction of the total).
- Rename dialog: fields left, every item right (old name muted beside the new one,
  scrollable); colors show matches, `$&`, numbers, regex groups and typed text, in the
  inputs, a legend and the preview. `Alt+1/2/3` are gone (type the codes).
- Name search: `*` and `?` wildcards in text mode; `Ctrl+R` switches to a regular
  expression.
- Search inside files: `Tab` in the search switches to a "containing" field; hits show
  their first matching line and the preview starts there. Folders in the results end in `/`.
- Reading a file also works in the search: `→` on a hit (cursor at the end of the query).
- In the search `A` selects every hit and `R` renames the hit (or the selection); both
  stay in the search.
- Rename dialog: codes in the inputs and the legend sit on a faint background of their
  color; matches in the old names are dimmed.
- Dates are shaded relative to the folder: its newest item 60 %, its oldest 30 % (on a
  log scale of age), so a folder of old files still shows which are newer.
- The spaces picker's cursor goes on into the drives (`Enter` goes there, `e` ejects).
- Eject a drive: `Tab`, `e`, its number; waits for running copies, then unmounts and
  powers it off (udisks, else gio or umount).
- Copying onto another disk first checks the free space and, on FAT32/exFAT sticks, file
  sizes over 4 GB and names those can't hold; it refuses before writing anything.
- `Ctrl+Shift+digit` moves on the same disk and copies to another one (a USB stick, an
  external disk); a copy flies in teal with a `+`.
- Drives borrow a free space number while plugged in, counting down from 9: `Shift+digit` goes there,
  `Ctrl+Shift+digit` copies onto it; plugged in again, a drive gets its number back.
- Drives: USB sticks, SD cards and external disks appear in a Drives section below the
  spaces with their free space (peach when low, red when nearly full); click to go there.
- Messages after an operation say how to take it back ("· U to undo", after an undo
  "· Y to redo").
- `S` in the search orders the hits: best match, name, date, size, extension.
- A folder that just became a space (new folder, moved into) pulses in the sidebar.
- Trashing or moving away the focused item keeps the cursor in place (the next item, or
  the one before at the end) instead of jumping to the top.
- Target panel (experimental): `Ctrl+←` on a folder, or `→` on a space in the
  picker (`Tab`), shows it beside the list, joined by a line to its space's number;
  while it is open `M`, `C` and `Ctrl+←` on a file send there (one after another),
  arrivals glow, `Ctrl+→` or a click swaps the two, `Esc` closes it.
- Folder preview: "in" and "files" shaded, no "below"; the "Directly" row is gone; the
  modified time says how long ago; the size histogram is dotted and lighter.
- Quick edit: `Ctrl+F` finds in the file as you type, with the count; `↓↑` step
  through the places, around the end.
- Markdown preview reads like a page: joined paragraphs, headings without `#`, links as
  underlined text, bullets and task boxes, quotes, highlighted code blocks; search hits,
  scrolling and quick edit still find the right source line.
- Quick edit: selection (keyboard keys that work in Konsole, and the mouse), copy/cut/
  paste, undo/redo inside the editor, `Alt+↑↓` moves lines, `Tab`/`Shift+Tab` indent
  lines; lines cut off at the edge are marked `‹ ›` when not wrapping (the preview too).
- Quick edit outlines the preview panel (the focus color), so the editing state stands out.
- The text preview wraps long lines too; `Alt+Z` switches wrapping for the preview and
  quick edit (config `wrap`).
- Quick edit wraps long lines (`Alt+Z` toggles); from a content search it starts on the
  word, which is marked.
- Fix: in the search's "containing" field, uppercase letters are text, not commands.
- Reading a video or PDF, the footer says "seek" / "turn pages" instead of "scroll".
- Quick edit: `→` while reading a text file edits it in place, with highlighting, line
  numbers and marks for changed lines; `Ctrl+S` saves (checked against changes on disk,
  line endings kept, written atomically) and `U` undoes a save.
- Video preview scrubs: the wheel or `↑↓` while reading steps through 50 positions, with
  a small timeline and the time.
- PDF preview turns pages: the mouse wheel over it, or `↑↓`/`PgUp`/`PgDn` while reading
  it; "Page 2 / 14" shows where you are.
- Pressing a space's key again while in it goes to the space's root.
- Rename dialog: click a field to focus it (cursor where clicked) or a switch to flip it.
- Archive preview: zip (also `.nupkg`, `.jar`, `.docx`, … by content), tar and `.tar.gz`
  show their file count, unpacked size, extensions and sizes inside and their first level.
- Footer: while everything selected is in the shown folder, it offers `P` copy paths,
  rename and the rest instead of move/copy here (which need another folder first).
- Clicking an extension or size in a folder's preview goes into the folder and searches
  it for those files.
- A thin rule in the preview between the facts and the content.
- The status in the list's bottom border reads `13 selected · name · 1/13`, without
  the bracket lines.
- The cursor row stands out more: a lavender tint and a bar on its left.
- Reading a file: `→` on a file widens the preview; `↑↓`/`PgUp`/`PgDn` scroll it,
  `Shift+↑↓` go to the previous / next file, `←` goes back.
- The mouse wheel over a text preview scrolls it (with a scrollbar); text previews show up
  to 5000 lines.
- The preview panel has no frame (more room); folder stats go side by side from 44
  columns.
- Folder preview: extensions and a size histogram of everything below, from the size
  scanner's walk.
- Empty folders are marked `(empty)`; folders with only folders (and no files) below,
  once counted, `(no files)`.
- The mouse wheel only scrolls; a scrollbar shows on the list and the search.
- Hidden files are shown by default (`H` toggles).
- Search lists up to 2 million paths and shows every match (no cap at 1000); the
  frame reads `12345 files`, or `123/12345 files` once narrowed, and says when the
  listing hit its limit.
- While searching, the sidebar sums up the matches: counts, total size, extensions as a
  bar, a log-scale histogram of file sizes. Click an extension or a size to filter by it.
- Search shows file sizes; capitals work as commands there (`Q` quits). `Enter` opens
  the hit, `Esc` goes to its folder, `Backspace` on an empty query leaves.
- `←` goes to the parent folder, `→` enters the focused folder (or reads a file);
  `Backspace` goes up, `Enter` opens.
- The list title shows the space as a keycap, then the folders inside it, dimmed by role.
- Search as plain text by default, fuzzy as a toggle.
- Real images in Konsole (kitty direct placement); previews prefetched, no flashing.
- Clipboard: paths, files (paste into other apps), paste files; drag via ripdrag or dragon-drop.
