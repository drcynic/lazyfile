# lazyfile

A fast, keyboard-driven, single-panel file manager for the terminal, in the spirit of
[lazyissue](https://github.com/pixtur/lazyissue) and lazygit.

For people who want the speed of Total Commander or ranger in a terminal, without a
long learning curve: Total Commander's type-to-filter (or vim keys), single-letter
commands, and undo for everything.

*An independent project, not affiliated with lazygit, Total Commander or Double Commander.*

**Status: early.** It works day to day on Linux; macOS and Windows build but are untested.

![Every folder's total size, with file types and a size histogram for the focused one](docs/screenshots/folders.png)

## Highlights

- **Fast. Very.** Folders open instantly, even big ones; slow work (sizes, previews,
  copies) runs in the background and the UI never waits on the disk.
- **Instant folder stats.** Every subfolder's total size, live as it's counted, plus
  file types and a size histogram for the focused folder.
- **File actions with undo.** Move, copy, rename, trash: all journaled, all undoable
  with `U`, even after a restart.
- **Integrated preview** for images, videos (with seek bar), PDFs, Markdown, source code
  with syntax highlighting, archives and folders.
- **Integrated text editor.** Fix a config line in the preview pane without leaving.
- **Intuitive.** Total Commander's type-to-filter or vim keys, the keys you need always
  shown at the bottom. And it tries to be nice to look at.

![Markdown preview](docs/screenshots/preview.png)

![Searching for text in Markdown files below a folder, with the hit in the preview](docs/screenshots/search-text.png)

![Editing a search hit in place](docs/screenshots/search-edit.png)

![Searching for file names below a folder, with matches counted by type and size](docs/screenshots/search-names.png)

![Two panels, the other list on the left, with an image preview](docs/screenshots/panels.png)

---

## Contents

- [Highlights](#highlights)
- [Install & run](#install--run)
  - [On Windows](#on-windows)
  - [Staying in the folder you left](#staying-in-the-folder-you-left)
- [Layout](#layout)
- [Concepts](#concepts)
  - [Keys: vim or commander](#keys-vim-or-commander)
  - [Selection across folders](#selection-across-folders)
  - [Moving and copying with one panel](#moving-and-copying-with-one-panel)
  - [Jump list](#jump-list)
  - [Drives](#drives)
  - [Archives](#archives)
  - [Collections](#collections)
  - [Two panels](#two-panels)
  - [Comparing folders](#comparing-folders)
  - [Snapshots](#snapshots)
  - [Zipping folders](#zipping-folders)
  - [Undo](#undo)
  - [Folder sizes](#folder-sizes)
  - [Sizes and dates](#sizes-and-dates)
- [Keyboard shortcuts](#keyboard-shortcuts)
  - [Renaming many files](#renaming-many-files)
  - [Search](#search)
  - [Key bindings](#key-bindings)
  - [Command line](#command-line)
- [Mouse](#mouse)
- [Preview](#preview)
- [Files & configuration](#files--configuration)
- [Development](#development)

---

## Install & run

From source, with a Rust toolchain (edition 2024):

```sh
cargo build --release
./target/release/lazyfile            # the current folder
./target/release/lazyfile ~/Pictures # another folder
```

With Nix:

```sh
nix run github:pixtur/lazyfile
```

On Arch, `packaging/aur/lazyfile-git` builds the latest commit (`makepkg -si` there).
Ready-made binaries for Linux, macOS and Windows are on the
[releases page](https://github.com/pixtur/lazyfile/releases); see also
[packaging](packaging/README.md).

A [Nerd Font](https://www.nerdfonts.com/) gives the file icons; without one, set
`icons = "emoji"` or `"ascii"` in the config (or `LF_NO_ICONS=1`).

Optional tools make the preview richer: `ffmpeg`/`ffprobe` (video frames and facts),
`pdftoppm`/`pdfinfo` from poppler (PDF pages), `ripdrag` or `dragon-drop` (drag and drop
into other apps; on Windows it needs nothing extra).

### On Windows

**The preview tools**, with winget (open a new terminal afterwards, so the new `PATH`
counts):

```powershell
winget install Gyan.FFmpeg
winget install -e --id oschwartz10612.Poppler
```

**A Nerd Font for the icons.** *CaskaydiaCove Nerd Font* is Cascadia Code, Windows
Terminal's own font, with the icons added; *JetBrainsMono Nerd Font* is another good
one.

1. Download it from [nerdfonts.com/font-downloads](https://www.nerdfonts.com/font-downloads)
   and unpack the zip.
2. Select the `.ttf` files, right-click, **Install** (or **Install for all users**).
3. In Windows Terminal: **Settings** (`Ctrl+,`) → **Profiles: Defaults** → **Appearance**
   → **Font face**: pick *CaskaydiaCove Nerd Font* (or the one you installed), **Save**.

Other terminals have the font in their own settings. Without a Nerd Font, set
`icons = "emoji"` in the config.

### Staying in the folder you left

A program can't change its shell's folder, so lazyfile writes its last folder to a file
when you quit (`--cwd-file FILE`), and a small shell function goes there. Add one to
your shell's startup file and start lazyfile with `lzf` (any name will do).

Started without a folder, lazyfile opens where you left it last time (`start_in =
"last"`, the default); `start_in = "here"` opens the shell's current folder instead. A
folder given on the command line always wins (`lzf .` for the current one).

```sh
# bash, zsh (~/.bashrc, ~/.zshrc)
lzf() {
    local tmp dir
    tmp="$(mktemp -t lazyfile-cwd.XXXXXX)"
    command lazyfile --cwd-file "$tmp" "$@"
    dir="$(cat -- "$tmp")"
    rm -f -- "$tmp"
    [ -n "$dir" ] && [ -d "$dir" ] && [ "$dir" != "$PWD" ] && cd -- "$dir"
}
```

```fish
# fish (~/.config/fish/functions/lzf.fish)
function lzf
    set tmp (mktemp -t lazyfile-cwd.XXXXXX)
    command lazyfile --cwd-file $tmp $argv
    set dir (cat -- $tmp)
    rm -f -- $tmp
    if test -n "$dir" -a -d "$dir" -a "$dir" != "$PWD"
        cd -- $dir
    end
end
```

## Layout

```
╭ project ▸ car ────────────────────────────────────────╮╭──────────────────────────────╮
│  src/                          2148903  10:31         ││  Cargo.toml                  │
│  target/                   ~1903217664  4m ago        ││                              │
│  Cargo.toml                        942  10:12         ││ Size      942 bytes          │
│  README.md (faded)                2104  2024-03-02    ││ Modified  2026-12-12 10:12   │
╰─ 212G free ──────────────── 3 selected in 2 folders ──╯│ [package]                    │
╭ Selection ──────────────────────────── 3 items · 1.2M ╮│ name = "project"             │
│ IMG_0412.jpg                          ~/Pictures/2024 ││ …                            │
│ IMG_0413.jpg                          ~/Pictures/2024 ││                              │
│ notes.md                                    ~/project ││                              │
╰───────────────────────────────────────────────────────╯╰──────────────────────────────╯
 m move here  c copy here  p copy paths  spc select  esc clear selection  ? help
```

- **Center:** the folder: folders first, then files, with icon, size and date.
  The frame turns yellow while anything is selected. Bottom left: the free space of
  the drive the folder is on (also the system drive), orange and then red when it runs
  low (`drive_low_free`); bottom right: the order, hidden files, the count. Below it,
  while something selected is elsewhere, the [selection box](#selection-across-folders).
- **Right:** the [preview](#preview) of the focused item.
- **Footer:** the keys that matter right now, and the last undoable action or the
  progress of a running copy: a bar, the item being copied (after a few seconds the time left instead, `~20 min left`), and `ctrl-c stop`. In the lists, items still waiting in an operation carry a quiet dot `·`, the one worked on a spinner; done ones lose it (press it
  or click it; `Esc` never stops a copy). Quitting while something runs asks first:
  wait until it's done and then quit, stop it and quit, or keep working. New folders and files, renames, and moves on
  the same drive don't wait for a running copy, unless they touch what it touches (its
  sources, or the names it is making): those wait their turn.

## Concepts

### Keys: vim or commander

Two key schemes (and a variant); `keys` in the config picks one. The arrows, `Enter`, `Space`, the Ctrl
keys and Total Commander's F2/F5/F6/F7/F8 work in both. The footer and the command panel
(`:`, also `?` and `F1`) show the keys of the scheme in use.

**`commander`** (the default), as in Total Commander: plain keys go into the
quick filter at once, and **commands are Shift+letter** (the filter ignores case, so
capitals are free): `R` rename, `D` trash, `M` move, … `G` goes to a path, `H` shows
hidden files, `Shift+1`…`9` go to a [bookmark](#jump-list).

**`vim`** (`keys = "vim"`):

- `j` `k` down and up, `h` up a folder, `l` into a folder (or read the file; `l` again
  edits it), `gg` and `G` to the first and last row, `J` `K` extend the selection;
  `H` `L` back and forward through the folders visited (as in ranger); `` ` `` opens the [jump list](#jump-list).
- `/` starts the **quick filter**: type; `↑↓` (or `Ctrl+N` `Ctrl+P`) move between the
  matches meanwhile, `Enter` (or `→`) opens the match (into the folder, as `/name` and
  `Enter` in vim jump there), `Esc` clears it. Search below the folder is `Ctrl+F`.
  `Ctrl+N` `Ctrl+P` work as `↓` `↑` wherever you type into a list of matches: the
  search, the command line, `/` in a file being read (in the jump list `Ctrl+N` makes a
  folder).
- Commands are single letters: `s` sort, `a` select all, `p` copy the paths, `e` edit,
  `o` open, `u` undo, … (`Shift` plus the letter works too). **What changes files is on
  Shift**: `D` trash, `M` move, `C` copy, `R` rename, `N` new folder, `T` new file. A
  plain `d` slips in too easily, even for practiced hands; alone it only says that it
  needs Shift. `keys = "vim-direct"` puts these on plain letters too (`d` trashes, `m`
  moves, …), for those who want them there. `.` shows hidden files; go to a
  path is `Ctrl+L`; `Shift+1`…`9` go to a [bookmark](#jump-list) (digits alone do nothing),
  `-` back to the folder before (and again back, as `cd -`). `!` is `Shift+1` on many
  keyboards, so a shell command is `:!`.

The quick filter, in both: rows that don't match stay in place but fade to about 20 %,
and the cursor only stops on matches. `*` joins parts (`c*toml`), `^` anchors at the
start. `Esc` clears the filter; `Backspace` deletes from it (and, in the commander
scheme, goes up a folder when it is empty).

**Keyboard guard.** Mashed keys or a cat on the keyboard shouldn't empty a folder.
When two *different* weighty commands (trash, delete, move, copy, undo, redo) come
within half a second, the second is held back with a note ("Cat on the keyboard?
Skipped the move, too fast after the trash").
The first one ran as usual and undo (`U`, vim: `u`) takes it back. The same command twice (`D` `D`) is
fine, and nothing waits: there's no delay on any key. `keyboard_guard_ms` sets the
time (0: off). It works the same in both key schemes.

### Selection across folders

`Space` (or `Insert`) selects. The selection is a set of paths and **stays when you
change folders**: select a few files here, a few there, then act on all of them. Folders
that hold selected items get a yellow dot in the list; the bottom of the list says "N selected in M folders". `Esc` clears the filter first, then
the selection. Actions use the selection, or the focused item when nothing is selected.

While something selected is **out of sight** (in a folder no list on screen shows), the
**selection box** sits below the active list: `Selection`, the count and the total size in
its frame, then each item with its folder, or, when they don't all fit, each folder with
how many are selected in it (8 rows at most, a third of the column). Click a row to go
there (on an item: its folder, the cursor on it). Where you selected, the list is the
selection, so the box stays away.

### Moving and copying with one panel

There is no second panel. Instead:

- **Pick where:** `M` (move) or `C` (copy) on the selection, or else on the focused item,
  opens the [jump list](#jump-list) titled "Move photo-001.jpg to" (or "Copy 3 items
  to"). Type a few letters of the folder's name: the bookmarks, the folders you visited
  and folders found in the folder index match. `Enter` moves or copies there, a bookmark's
  digit sends it to that bookmark at once, `Esc` cancels. The list stays where it is.
- **Bring it here:** select what you want, go to the target folder, and `M` moves the
  selection here, `C` copies it here (a selection made in another folder always comes
  here).

Or, with two lists side by side: open [two panels](#two-panels) (`Tab`), go to the target in the
other list, and `M` or `C` there. Copying into the folder the files are in makes
duplicates (`name (2).ext`); `:duplicate` makes one under a name you type (it starts
from the item's own name, as rename does; bind it to a key in `[bindings]` if you use it
often). When names exist already a dialog asks: keep both,
overwrite (the old files go to the trash) or skip.

### Jump list

`` ` `` (the key above `Tab`, left of `1`) opens the **jump list** in a column on the left;
the lists move right, one or both of two panels, and the preview stays while there is room (on other layouts the key above `Tab`: `^` with `keyboard_layout = "de"`, `§` with
`"ch"`, `²` with `"fr"`; on US-International, where `` ` `` is a dead key, press it twice or
`` ` `` then Space: the doubled one counts once): your **bookmarks**
(in your order), the **drives**, and the **recent** folders (the history, newest first; folders you just made lead). It acts on
the active list. No row is focused when it opens: the list still shows where you are.

- **Type to filter** (the name shown and the path); `↑↓` show each folder in the list at
  once, `Enter` stays there, `Esc` (or `` ` `` again) goes back where you were. A folder
  picked here starts on its top row (`Shift+1`…`9` and `Esc` come back to the row you were on).
- **Folders you never visited** show too, under "found": the best matches by name from the
  [folder index](#files--configuration) (folders below your home and bookmarks, walked in
  the background), ranked by how well the name matches, how near home or a bookmark the
  folder is, and whether you were there lately.
- **`1`…`9`** go to the bookmark with that number, its own folder (as `Enter` on its row
  does). `Shift+1`…`9` in the list are the other way: back to where you were inside it.
  Digits filter only inside a folder you went into.
- **`→` goes into** the folder under the cursor (the focused row says how many folders it
  holds): the folder becomes the heading, with the search under it and its subfolders
  hanging from it (typing filters them), the cursor on the first one, while the list beside
  shows what's in the one under the cursor. `→` again goes deeper, `←` back out (the filter
  as it was). `↑` onto the heading, then `Enter`, goes to (or moves into) the folder itself.
- **`F7`** (or `Ctrl+N`) makes a folder in the one under the cursor, and goes into it:
  the place to sort into often doesn't exist yet.
- **`Ctrl+→`** opens the folder under the cursor as the other list
  ([two panels](#two-panels)); yours stays where it was.
- **Bookmarks** exist only because you added them, and nothing replaces them:
  - `Insert` bookmarks the folder under the cursor (a recent folder, a drive, where you
    are), at the end, without a number;
  - `Shift+1`…`9` gives the row that number (a folder that isn't a bookmark yet becomes
    one); a bookmark that had the number loses it. A number changes only when you change it;
    its own number again takes it off (the bookmark stays);
  - `Shift+↑↓` moves a bookmark up or down (its number goes along);
  - `F2` gives it a name of its own (empty: the folder's name again);
  - `Del` removes it (only the bookmark; the folder stays), `Ctrl+Z` brings it back.
- **`Ctrl+E` on a drive** ejects it (see [Drives](#drives)). `Del` never does.
- Capital letters don't filter (the filter ignores case); `Shift+Q` quits lazyfile.
- `W` in the list bookmarks the focused folder (on a file: the one shown), at the end,
  without a number.

**A typed path.** Text that starts with `.`, `~` or `/`, or holds a `/`, is a path from the
folder you're in: `..` up one, `../archive` beside it, `sub/dir` below it, `~/Pictures` or
`/mnt/x` anywhere. The first row shows where that is, the rows below the folders it could
go on to; `Tab` completes the name (the row under the cursor, or as much as they share),
`Enter` goes there, `Ctrl+→` opens it as the other list. In a path, digits are just digits.

Bookmarks are kept in `bookmarks.json` in lazyfile's state folder. The first time, it is
made from the spaces of earlier versions (`spaces.json`): pinned ones become bookmarks with
their numbers, the others go into the history.

### Drives

USB sticks, SD cards and external disks that your desktop mounts show up by themselves
in the **drives** section of the [jump list](#jump-list), and leave it when they're
unmounted; a message says when one is plugged in. Each shows its name and its free
space; the free space turns peach when less than 15 % is left and red below 5 %
(`drive_low_free`), in the jump list as on the bottom of the list's frame (for the
drive you're on). A drive you use often can be a bookmark with a number like any folder.

Before copying onto another disk, lazyfile checks, and refuses before writing anything:
- that it fits in the free space;
- on FAT32 (most small sticks): that no file is over 4 GB;
- on FAT32 and exFAT: that every name is allowed there (no `: ? * " < > | \`, no
  trailing dot or space).

The message names the first files in the way; deselect them, rename them (`R`) or
pack them, and send again.

**Eject:** `Ctrl+E` on the drive in the [jump list](#jump-list). lazyfile waits until running copies are
done, leaves the drive if you're on it, unmounts it (which writes out what's still
cached) and powers the stick off, through `udisksctl` when installed (else `gio` or
`umount`). The message tells you when it's safe to pull out.

lazyfile looks for disks mounted below `/run/media/$USER`, `/media/$USER`, `/media` and
`/mnt` (set `drive_roots` to change that). Network mounts aren't drives.

**Windows:** the drive letters are the drives: built-in disks (`C: Windows`, `D:`) as
well as sticks and card readers with a card in, each with its label (built-in disks
without the stick's icon).
Built-in disks are never ejected. lazyfile
can't eject a stick on Windows yet: use Safely Remove Hardware. Network drives aren't
listed (`drive_roots` has no effect).

**iPhone and iPad:** plugged in over USB, unlocked and trusted, a phone shows up as a
drive under its name, with the folders a desktop file manager shows (`DCIM` for photos,
`Downloads`, …; not each app's own documents). lazyfile mounts it with `ifuse`
(libimobiledevice: `ifuse`, `idevice_id`, `idevicename`) in a folder of its own below
`$XDG_RUNTIME_DIR/lazyfile/phones`, and unmounts it when it's unplugged. Eject unmounts it
until it's plugged in again. A phone that isn't trusted yet says so: unlock it, tap
"Trust", and it comes up a few seconds later. Phones mounted with `ifuse` by hand are
listed too. Its folders get sizes like a stick's (counting goes slower over the phone's
link). `mount_phones = false` turns this off; without the tools nothing happens.

A drive mounted read-only says `read-only` instead of its free space, and lazyfile
refuses to change anything on it right away, with a message (Linux mounts Mac drives
formatted with journaled HFS+ read-only). Copying from it works as usual.

### Archives

`Enter` or `→` on a zip, tar or tar.gz goes into it like into a folder (also `.jar`,
`.nupkg`, `.whl`, `.apk` and other zips; a `.docx` is a zip too but opens with its
app). Inside, the list frame is orange and the title starts with an archive icon. Going
up (`←`) at its top comes back out, onto the archive. The list, the quick filter, the
sorting, the selection and the history work as in any folder; a folder's size is what
its files take unpacked. The preview shows files inside (unpacked to a temporary file
for that, up to 512 MB), and `Enter` opens one with its app the same way.

**Copying out:** select items inside (folders too, also from several folders of the
archive) and copy them like any files: `C` in a real folder, into the other of
[two panels](#two-panels) (always a copy from an archive).
They are unpacked there, the archive stays as it is. Before anything is written, every
name is checked (names with `..`, absolute paths or drive letters are refused) and the
unpacked size must fit on the drive; each file must come out at the size the archive
says it has (and for zips with the right checksum), otherwise it stops and removes what
it wrote. Dates are kept. Links inside an archive aren't made: the message counts them.
`U` undoes it (the unpacked items go to the trash, if unchanged).

**Unpacking:** two commands unpack an archive (or each selected one) beside itself:

- `:extract` (or `:unpack`) keeps the archive.
- `:unzip` then moves the archive to the trash: the way back from
  [`:zip`](#zipping-folders), which replaces a folder with its zip.

An archive that holds one folder (`photos.zip` with `photos/`, as `:zip` makes them)
gives that folder; one with several items gives a folder named after it
(`pack.tar.gz` → `pack/`), so nothing spills out. When that name is taken, nothing is
unpacked. `U` undoes either: what came out goes to the trash (and after `:unzip` the
archive comes back).

Nothing inside an archive can be changed yet, and moving out isn't possible (it says
so; copy instead). The search (`/`) doesn't go into archives. Encrypted zip entries
aren't unpacked. Both writing into zips and search come later (see
`agentic/plans/archives.md`).

### Collections

The collection is a set of real files and folders from anywhere, gathered over time: the
selection here, a search's hits there, a command's results. There is one. It lasts:
leaving it, `Esc` and quitting keep it, until you drop it.

It opens like a folder, with the filter, preview and keys of one. Each row shows its path
as the search does (`~/Pictures/2024/photo-001.jpg`), with its size and date; there is no
size bar, since the rows come from many folders. What you do to a row you do to the real
file: copy, rename, trash (journaled and undoable as always). `M` moves the real files out
of their folders, and their rows out of the collection (undo brings both back). Moved any
other way (renamed, or from a folder list), a file stays in the collection under its new
path. One that is gone (deleted behind lazyfile's back, or trashed) shows as "gone" until
you take it out.

- **`:collect`** adds to it: the selection; without one, a search's hits (`:collect` in the
  search, which you stay in); else the paths in the command output shown (`:!find . -name
  "*.jpg"`, or `:find_duplicates`, whose groups it collects). Paths it has stay once. You
  stay where you are.
- **`:collection`** opens it. So does its row at the top of the [jump list](#jump-list),
  which says how many paths it holds; `M` / `C` onto that row add the files to it
  (nothing moves).
- **`X`** (`:uncollect`) takes the selection (or the focused row) out of it. The files stay
  where they are: taking out of the collection and trashing are never the same key.
- **`:replace_collection`** makes the selection (or a search's hits) the whole collection,
  after a question; `U` brings the old list back.
- **`:collect_missing`** (two panels) makes the files below this folder that the other
  folder doesn't have the collection, after a question. Made for bringing new photos from
  a phone onto a drive where the older ones were renamed and sorted: a file counts as
  there when something below the other folder has its content, whatever its name or
  folder. A size nothing over there has is new without reading anything; the same size
  and date (renaming and copying keep the date) count as there, not read either; only a
  same size with another date is read to decide. Then `:collection`, `A`, and `C` into an
  inbox folder over there: **copied out of the collection, its rows become the copies**,
  so what came in stays at hand to rename and sort (`U` undoes the copy, and the rows are
  the originals again).
- **`:drop_collection`** empties it, after a question. Its file goes to the trash, so `U`
  brings it back; the files in it stay.
- `←` (Backspace) goes back to the folder you opened it from, on the row focused if it is
  there.
- `… | lazyfile` adds the paths piped in, and starts in the collection.
- The collection is a small text file, `collection.collection` (a header line, then one
  path per line) in the state folder (`collections/`); to keep a set of paths, copy it
  under another name. Any collection file opens like a folder, wherever it is.

### Two panels

Sorting into one place is easier when you can see it, and work in it. `Tab` opens two
panels: a second list in the focused folder (on a file: this folder), on the side it was
when two panels were last closed (at first on the right); this list stays the active one.
`Ctrl+←` on a
folder opens two panels: that folder on the left, narrow, and the list you're in, wide,
still the active one (`Ctrl+→`: the folder on the right). On a file they open where they
were last (or here); with two panels open, `Ctrl+←`/`Ctrl+→` on a file put the other
list on that side (toward it they only say that `M` moves and `C` copies). Neither ever
changes which list is active. The narrow list is framed like the active one, in quiet
colors, with its bookmark as a tab in the title; its cursor is only a faint bar, while the
active list's cursor row is brighter, so the eye finds the active one at once. In the [jump list](#jump-list), `Ctrl+→`
opens the folder under the cursor as the other list. The preview narrows to 70% of its
width, and gives way on a narrow screen.

- **`Tab` switches:** the other list becomes the active one, wide, with its own folder,
  cursor, filter and history; this one becomes the narrow one. Each list keeps its
  place in its column; the divider slides across (as it slides open when two panels
  open), and the sizes and dates fade over to the list becoming wide. The [jump list](#jump-list) and `Shift+1…9`
  act on the active list.
- **`M` and `C` go to the other list:** the selection, or else the focused item, moves
  or copies into its folder, and what arrives glows there. The footer says where
  (`M move → exports`). A selection made elsewhere (on the other side, or before you
  came here) comes into the list you're in instead: select on one side, `Tab`, `C`
  (the footer says `copy here`).
- **`Ctrl+X` swaps the sides:** the active list moves to the other side and the other
  list comes over, each with its folder; the active one stays active, with its cursor
  and selection (the divider slides across).
- A click on the narrow list switches too; the wheel scrolls it.
- `Esc` goes back to one panel, after clearing the filter and the selection first (it
  doesn't stop a running copy).
  The two panels step aside while reading a file or searching.

See `agentic/plans/two-panels.md`.

### Comparing folders

`:compare` (two panels only) compares the two lists' folders, all the way down (the list
fills in as pairs are found; the bottom rule says how far it got, and choosing and
syncing wait until it's done; moves are linked at the end): the
active list is the left side (with the right one active, the left one becomes active
first). The view takes the screen: two equal halves, each with the file's name, size
and date on its side, and between them its state and direction: `▶` only on the left
(its name shows very faintly on the right, where a copy would go), `◀` only on the
right, `≠▶` different and newer on the left, `◀≠` newer on the right, `≠` different but
neither is newer, `=` the same (faded). A folder that is only on one side is one row,
with its files counted. Sizes look as in the list; dates are shaded by age as in the
list, over both sides together (the newest brightest). On the right: the focused pair's
size and date (once when the same; else left over right, the characters that change
bright; the exact bytes in brackets), and which is newer by how much.

![Comparing two builds: new, newer and different files on each side, the bytes that differ in the preview](docs/screenshots/compare.png)

**By content** (the start): whether two files differ is decided by what's in them.
Another size: different. The same size: both are read, and the bytes decide; the same
bytes are the same file whatever the dates say (`=`, "only the date differs"). The date
only tells which way a different file would go (the newer one wins). `b` switches to
**by size and date** (quick: nothing is read; the same size and date count as the same),
for slow drives, phones and network folders.

- Dates within 2 s count as the same (FAT keeps 2 s steps), and so do dates apart by
  whole hours when the size is the same (time zones on FAT/exFAT drives).
- Below the facts: what differs inside the two files. Text files (up to 2 MB) line by
  line: lines only on the left with a green bar, only on the right with a blue one, a
  few same lines around each change (`⋯ 120 same lines` for the rest). A line changed
  on both sides shows the left version over the right one with the changed words
  marked; when they lie past the edge, both start shortly before them (`…`). `w` (or
  `Alt+Z`) wraps long lines. Other files byte
  by byte: how many bytes differ, and the rows that do as a hex dump with the two sides
  stacked (the address once, the left bytes and their text, the right ones under them),
  the differing bytes bright. Under the count, two lines show where in the file the
  changes are: a peach dot over each spot that changed, above a dim line of dots for
  the file's length (for text too, by line). `→` (`Enter`) widens it to read: `↑↓` `PgUp` `PgDn` scroll, `Shift+↑↓` the
  next pair, `←` `Esc` back.
- The two folders meet in the middle of the top rule, at `⇄`, short: the part that
  tells them apart bright, one parent before it dim (`…/Debug/net10.0 ⇄
  …/Debug/net10.0-keep`). Under them, what would go across, mirrored: `3 new ▶  28 newer ≠▶`
  on the left (missing on the right / replacing an older one there), `◀≠ 0 newer  ◀ 55
  new` on the right. The bottom rule
  has the options (`b`, `f`) on the left and the same files counted on the right
  (and those that differ with neither newer, if any).
- A file on one side only has nothing to compare with: the side pane previews it as
  the list does (text, Markdown, images, PDFs, …), and the wheel scrolls it.
- **Moved files.** A file only on one side may be on the other side under another
  path: moved, or renamed. Files of the same size are matched by their contents (each
  read at most once, and only when its size is on the other side too); another name
  counts only from 128 bytes on, and only when few files have that size. By size and
  date (`b`), only the same name, size and date count, as a probable move. The two rows
  are linked: a teal arrow in the middle points up or down to the other half (`↗` `↘`
  on the left, `↖` `↙` on the right; fainter when probable or only partly moved), and
  the facts say where it is ("moved: on the right as docs/report.txt"). A folder that
  moved is one link to where most of its files went ("all 412 files on the right in
  archive/photos/", or "partly moved: 312 of 412"). The bottom rule counts them (`↘ 3
  moved`). A file or folder **renamed** in its folder is one row: the old name on the
  left, the new one on the right, `≈` between them (`≈▶` `◀≈` with a direction). A
  moved row isn't new, and nothing is proposed for it: copying it across
  would make a duplicate. `>` and `<` sync it by **moving** instead: `>` moves the right
  one to where the left one is, `<` the left one to where the right one is (on its own
  side, the folders it goes into made). The facts show both moves, the chosen one in
  yellow (`< on the left: report.txt → docs/report.txt`), the bottom rule counts what's
  to move, and the question says on which side (`1 moved on the left`). A moved folder
  goes as one move; one that only partly moved, or whose files are at the top on the
  other side, is copied as before. Undo takes the moves back with the rest, and removes
  the folders made for them.
- On a moved row, a teal line joins it to its other half through the middle
  (`─╮ │ ╰──`), and the other half is tinted; when that is off screen, the line ends at
  the edge with `↓` or `↑`, and the facts say how far ("tab: the other half, 37 rows
  down"). `Tab` jumps there, and again back. Below the facts: the file's preview (the
  same bytes), or for a probable move (not read) what differs between the two.
- **Syncing** works like a selection: choose the rows, check, go. Each row has a
  direction: proposed, the newer file or the one only on one side goes across; files
  that differ with neither newer have none (`≠`, or `·` on one side only). `Space`
  chooses the focused row (or not) and moves on, `a` chooses every listed row that can
  go (again: none), `>` `<` set the direction (and choose it). A chosen row has a full
  arrow `▶` `◀`, its source in the selection yellow and what it would replace crossed
  out; one not chosen a small dim `▸`
  `◂`; a direction set by hand is mauve. The middle of the bottom rule sums up what goes each
  way, under the arrows (`29 · 8.3M ▶ ┊ ◀ 55 · 4.9M`): what's chosen, in yellow, or
  with nothing chosen, what could go. `c` arms the sync (with nothing chosen, everything
  that could go; cancelling chooses nothing again): the arrows turn orange and the
  footer asks once with the totals. `y` copies every
  chosen row its way as one batch: what's replaced goes to the trash first, dates are
  kept, and a file changed since the comparison stops it before anything is
  overwritten (compare again with `F5`). It must fit on each side first. Afterwards the
  two folders are compared again; `u` undoes the whole sync (and compares again).
  Nothing is ever deleted to make two folders match, and a file never replaces a folder
  of the same name.
- The mouse: the wheel moves through the pairs, or over the differences scrolls them; a
  click focuses a pair.
- `f` (filter) cycles what's listed: changed and new (files on one side only; the start),
  all (the same files too), changed (only files on both sides that differ), moved; kept
  between runs. Folders come
  first, as in the list.
- `b`: by content or by size and date (not `d`, which trashes in the list), `F5`
  compare again (not `r`, which renames), `Ctrl+X` swaps the sides (the two panels too), `Esc` back to the two panels.
- `search_skip` (`.git`, `node_modules`) is left out on both sides and counted in the
  bottom border.

Nothing is changed yet: syncing (directions and copying) comes next, see
`agentic/plans/compare-sync.md`.

### Snapshots

A snapshot records what a folder holds: every file's name, size, date and a checksum
of its bytes. The file contents themselves aren't included. It's one file to keep or
send, and later it opens like a folder and compares like one. For example: someone has
a problem with an installed program; they take a snapshot of the installation and send
it; you compare your own installation against it and see what's missing, extra or
different, also files changed in place with the same size and date.

- **Taking one:** `:snapshot` writes one of the focused folder (on a file: of the shown
  folder) into the shown folder, named `<folder>-<date>-<time>.ncdu.json`. Without the
  screen, for instructions to someone else:

  ```sh
  lazyfile snapshot "C:\Program Files\SomeApp"        # or: lazyfile snapshot ~/apps/some-app -o some-app.ncdu.json
  ```

  It prints the file it wrote. Links are listed, never followed; files that can't be
  read are listed without a checksum. An existing file is never replaced.
- **Opening one:** `→` (`l`) on a snapshot goes into it as into an archive, whatever
  its name (in the list it has a `/` after its name, in mauve, as archives do, and
  says `(snapshot)`; a zip by another name, `.nupkg` or `.jar`, says `(zip)`;
  `Ctrl+→` opens it as the other list): a read-only folder with the sizes and dates as they were. A file's preview
  shows its checksum; there's no content to show, and file operations have nothing to
  work on there.
- **Comparing:** with two panels, one in a live folder and one in a snapshot (or two
  snapshots), `:compare` compares them like two folders. By content (the default), a
  file of the same size is checked by checksum: the snapshot's against one worked out
  from the live file. Syncing is off: nothing can be copied into or out of a snapshot.
- **The format** is ncdu's JSON export (with dates), so `ncdu -f` and `gdu -f` can browse
  a snapshot too; each file adds an `xxh3` field, a 64-bit XXH3 checksum. That's a fast
  checksum: it shows that a file changed, but it isn't made to resist deliberate
  forgery. ncdu and gdu exports open in lazyfile too (without checksums: compared by
  size and date).

### Previewers

A previewer is a program that turns a file into a picture or text, named in the config.
lazyfile runs it for the files it matches, before its own previews; if it fails or
isn't installed, the preview is lazyfile's own, with a line saying why.
A previewer comes before the built-in DICOM preview too: one you set up for DICOM
(`dcmj2pnm`, `dcm2img`) can go, the built-in one is quicker.

```toml
[[previewers]]
name = "RAW"                            # shown in the facts: "via RAW"
match = ["*.cr3", "*.nef", "*.arw"]     # names (case ignored), or bytes at an offset (magic:hex:89504e47@0)
command = ["exiftool", "-b", "-PreviewImage", "{path}"]
output = "image-stdout"                 # the picture's bytes on stdout

[[previewers]]
name = "3D"
match = ["*.stl", "*.obj", "*.glb"]
command = ["f3d", "--output", "{out}.png", "{path}"]
output = "image"                        # a picture written at {out} (an extension may be added)

[[previewers]]
name = "media info"
match = ["*.mkv"]
command = ["mediainfo", "{path}"]
output = "text"                         # text on stdout (colors removed)
```

- **Placeholders:** `{path}` (the file), `{out}` (where to write, in lazyfile's private
  folder), `{width}` `{height}` (the preview's size in pixels), `{page}`.
- **Bytes:** `magic:TEXT@OFFSET`, or `magic:hex:89504e47@0`; without `@`, at the start.
- **Safe:** no shell runs the command; a file name is one argument, whatever it holds.
  A program gets 10 seconds. What it gave is kept for the file as it is, so going back
  to it doesn't run it again.
- Mistakes in an entry (no command, an unknown placeholder, `image` without `{out}`)
  are told at start.

### Zipping folders

`:zip` packs the focused folder (or each selected one) into a zip beside it
(`photos/` → `photos.zip`), for old projects and package folders that are thousands of
files nobody opens: one file instead of many makes a drive quicker to count and search.
The zip holds the folder itself, so unpacking it (`:unzip`) brings the folder back. Photos,
videos and archives are stored as they are, the rest is compressed; symlinks are kept
as links, empty folders, dates and permissions are kept.

The zip is written as `photos.zip.part`, then **read back in full and checked against
the original** (every file, its size and checksum). Only then is it renamed and the
folder moved to the trash. Anything wrong on the way and the folder stays untouched.
`u` undoes it (the folder back, the zip to the trash).

**`:pack`** puts the selection (or the focused item), files and folders together, into
**one new zip**, and the originals stay where they are. It asks for the name: one item
offers its own (`photo-001.zip`), several the folder they are in (`project.zip`); `.zip` is
added when you leave it out. The zip goes where `C` would copy: into the other list with two
panels, else into the folder shown. It is written and checked the same way; `u` moves it
to the trash. Two items with the same name (from a collection) can't go into one zip.

On an external drive, the trash is on that drive: the space comes back when the trash
is emptied.

### Undo

Every operation can be undone with `U` (and redone with `Y`), **also after a restart**.
Deleting means moving to the system trash; undo takes the items back out. Before
undoing, lazyfile checks that nothing changed since: a copy that was edited afterwards
isn't removed, a file isn't moved back over a new file of the same name. Every step is
written to a journal before it runs. **`:journal`** reads it back: what lazyfile did, operation
by operation, every path from → to (an undo too: "restored ~/Pictures/photo-001.jpg (from the
trash)"), and how each ended, a failed step and why included.

Moving a single file in view to the trash asks nothing (undo is one key away). A folder,
several items, or items in other folders (a selection) ask first. The question for a
folder offers `a`: yes, and don't ask again for folders. That writes one line,
`confirm_trash = "multiple"`, at the top of your `config.toml` (nothing else there
changes); set it back to `"folders"` to be asked again, or to `"always"` to be asked for
every item.

`Shift+Del` deletes for good, after a question; that can't be undone. Neither can what
a command from the [command line](#command-line) does.

### Folder sizes

Folder sizes are counted in the background, the visible folders first, and cached.
`~1.2G` marks a total from an earlier run that is being recounted (a folder's date
doesn't change when a file deep inside grows, so old totals are only estimates). `…`
means still counting. Symlinks aren't followed, other file systems and network mounts
aren't entered, hard links count once. Sort by size (`S`) re-sorts as totals arrive.
A folder still being counted shows what is known so far (`~421.9G`).

**Big, slow drives.** Some drives take minutes to count (an exFAT backup drive with a
few hundred thousand files). Give them an index: on the drive, run `:index_drive`, or
list them in the config:

```toml
index = ["Backup*"]             # drive names; or mount points: "/run/media/*/Backup"
```

`:index_drive` also counts the whole drive in the background, after the folders you
look at (moving around pauses it; it goes on from where it got), so the index is
complete. A folder goes into the index once everything below it is counted, so quitting
before the end leaves the folders being counted unfinished; the next time, lazyfile
fills in just those gaps by itself (the folders the index has, unchanged, aren't read
again). The preview of any folder on the drive says how far the index is: `Index
complete · saved 2h ago`, `unfinished, filling in the gaps…`, or `unfinished`. A drive
indexed once keeps its index whenever it's plugged in; to stop, delete its file in
`~/.cache/lazyfile/index/`.

lazyfile then keeps a list of every folder and file on that drive (names, sizes,
dates), on this computer, not on the drive (in `~/.cache/lazyfile/index/`, one file per
drive, found again wherever the drive is mounted). The next time the drive is plugged
in, folder sizes and the stats beside them show at once, marked `~` with the index's
age (`· index 3d ago`), while counting confirms them in the background and keeps the
index up to date. Saved when the drive goes away and on quit.

### Sizes and dates

Names are gray with a faint hint of the kind's color (folders bold and plain gray);
extensions are a little dimmer. Sizes have one decimal and a unit (`942`,
`12.3k`, `1.2M`, `110.0M`, `4.4G`, powers of 1000; the decimal points line up), colored by magnitude as in eza: bytes
dim, kilobytes gray, megabytes bright, gigabytes and terabytes warm. Folder sizes are
in parentheses, `(12.3G)`; the parentheses don't shift the numbers. Empty folders say so: `old/  (empty)`; folders with only
folders below, no files, too (`shell/  (no files)`, once their size is counted).

Unusual **permissions** are said the same way, for you: `(read-only)`, `(no access)`,
`(executable)`, and in peach `(set-uid)`, `(set-gid)`, `(writable by all)`; joined with
the rest (`photos/  (empty, read-only)`). A file you can read and write says nothing.
On FAT, exFAT and NTFS drives, where every file looks executable, only read-only and no
access are said. The preview shows the whole mode (`Mode  rwxr-xr-x (755)`, with the
owner when it isn't you). `permission_marks = false` turns the words off.

### Permissions

`:chmod` changes the permissions of the selection (or the focused item), written as
`chmod` takes them: `:chmod 644`, `:chmod +x`, `:chmod g-w,o-r`. `-R` changes everything
inside folders too; with `X`, execute goes only to folders and to files someone can run
already, so `:chmod -R a+rX` is safe on a mixed tree.

- Undoable, like everything: `u` puts each item's old permissions back, and leaves any
  that changed since alone.
- Links are left alone (a link's permissions are its target's).
- It asks first with `-R`, and before it takes your own access away (your read
  permission, or entering a folder).
- On Windows only the read-only flag of files: `-w` (or `444`) sets it, `+w` clears it;
  `+x` and the like say Windows has no such thing. Folders show no `(read-only)` there
  (Explorer uses that flag for customized folders like Documents).

It has no key; bind one in `[bindings]` (`chmod = "ctrl-p"`), and the key opens the
command line with `chmod ` typed.

A faint **bar** right of each size shows it against the biggest item in the folder (five
columns, in eighths of a column; folders blue), so where the space goes shows at a glance; folders
get theirs once counted. It needs room: a narrow list leaves it out. `size_bars = false`
turns it off.

In a **git repository**, a mark beside each size says what changed: `M` (or `D`, `T`)
changed and not staged (peach), a letter in green for what's staged (`A` added, `M`, `R`
renamed), `+` untracked (teal), `!` a merge conflict (red). A folder with changes below
it gets a `•` in the color of what matters most there. Ignored files and folders are
say `(ignored)` behind the name (files inside an ignored folder don't: the title
does), and where the ignoring starts they're dimmed too (less than hidden ones, the
icon too). Inside an ignored folder nothing is dimmed (it
would be everything); the title says `· ignored`.

Safe in a repository from anywhere (a download, a stick): lazyfile runs `git status`
so that nothing the repository's own config names is run (its `core.fsmonitor`
command, its filters). Submodules aren't looked into. The right end of the list's top line shows the branch, how far it is ahead or
behind its upstream, and how many files changed (`⎇ main ↑1 · 3 changed`). It's one
`git status` per repository, run in the background each time the folder is read
(`Ctrl+R` reads it again); git never takes a lock for it. Without git, or with
`git = false`, nothing shows.

`size_format = "bytes"` shows exact bytes instead, without separators: brightness groups
the digits (in each group of three the hundreds digit brightest, groups brighter towards
the front), and the hundreds digits are underlined (`size_underline = false` turns that
off); folder sizes are half as bright.

Dates are dimmer and read `2026-12-30 12:12`; changes of the last ten minutes read `3m ago`. Dates fade
with age, per folder: its newest date is the brightest, its oldest the dimmest, and minutes or
hours apart differ more than years apart, so what just arrived stands out.

New or changed files **flash** green for a moment, also when another program writes them.

Going into a folder, its list slides in from the right while the old one fades out
(going up: from the left, at full brightness at once). Sizes and dates stay where they are: what changes there
fades. When panels come, go or change size (a second list, Tab, the jump list, reading a
file, the selection box), they ease into their new places instead of jumping: a new panel
grows out of the edge beside it. When a path is too long for the title, going into or out
of a folder slides the shown part of it, so you see which part stays. `transitions = false`
turns all of this off;
`transition_ms` sets how long going into a folder takes (100 ms); panels take half again
as long.

## Keyboard shortcuts

The command panel (`:`, `?` or `F1`) shows them all in the app, for the scheme in use. The
table below writes the commands as in the `commander` scheme (`S`, `M`, `R`, …); with the
`vim` keys they need no Shift (`s`, …) except what changes files (`D` `M` `C` `R` `N` `T`
keep it; not with `vim-direct`), `/` starts the filter, `.` toggles hidden files (see
[Keys](#keys-vim-or-commander)).

| Keys | Action |
|---|---|
| *type* | Quick filter |
| `↑ ↓ PgUp PgDn Home End` | Move (with a filter: between matches) |
| `Enter` | Open folder / open file with its default app |
| `Backspace` | Parent folder (with a filter: delete its last character first) |
| `←` `→` | `←` goes to the parent folder; `→` enters the focused folder, or on a file starts [reading](#reading-a-file) it (it never opens a file) |
| `~` | Home folder |
| `Alt+←` `Alt+→` | Back / forward in the folders visited (passing through quickly doesn't count; jumps always do) |
| `` ` `` | The [jump list](#jump-list): where you are, your bookmarks, the drives, the recent folders. Typing filters, `1…9` go to a bookmark, `↑↓` shows each folder in the list at once, `Enter` stays there, `→` / `←` go into a folder and back out, `F7` makes one, `Ctrl+→` opens it as the other list, `Esc` goes back where you were |
| `/` `Ctrl+F` | Search below this folder |
| `:` | [Command line](#command-line): lazyfile commands, `:!cmd` shell commands |
| `G` `Ctrl+L` | Go to a path (Tab completes) |
| `Space` `Insert` | Select and move down |
| `Shift+↑↓` | Extend the selection |
| `A` | Select all matches (again: none) |
| `Esc` | Clear the filter, then the selection, then back to one panel |
| `M` `F6` | Move: the selection (else the focused item) to a folder you pick in the [jump list](#jump-list); a selection made in another folder comes here; with [two panels](#two-panels): to the other list |
| `C` `F5` | Copy, the same way |
| `Ctrl+←` `Ctrl+→` | On a folder: two panels, that folder the other list on that side. On a file: open two panels, or put the other list on that side. The active list stays active |
| `Tab` | [Two panels](#two-panels): the focused folder (on a file: this one) as a second list on the right, this one active on the left; with two: switch lists |
| `Ctrl+X` (two panels) | Swap the sides of the two lists; the active one stays active |
| `Shift+1…9` | Go to [bookmark](#jump-list) 1…9, back to where you were in it (again: to its own folder). `keyboard_layout` in the config says which characters Shift+digit makes on your keyboard |
| `-` (vim) | The folder before, and again back (as `cd -`) |
| `W` | [Bookmark](#jump-list) the focused folder (on a file: this folder), at the end, without a number |
| `R` `F2` | Rename: the name is edited in its row (several items: the rename dialog) |
| `N` `F7` | New folder (`a/b/c` makes nested folders) |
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
| `S` `I` | Sort by name / date / size / type; invert |
| `H` | Show / hide hidden files |
| `Ctrl+R` | Reload |
| `Q` `Ctrl+Q` `F10` | Quit |

### Renaming many files

`R` with several items selected opens a dialog in the style of Figma's, in the list's place
(the preview makes room; on a narrow screen it covers everything): the fields on
the left, every item on the right (old name muted, then the new one; it scrolls with the
mouse wheel or `PgUp`/`PgDn`). Click a field to type in it (the cursor goes where you
click), or a switch to flip it.

- **Match** (optional): the text to replace; empty means the whole name. With
  "regex" on (`Alt+R`), `$1`, `$2` refer to its groups.
- **Rename to**: `$&` is the current name, `$n` a number counting up, `$N` counting down;
  `$nnn` pads to three digits; `$T` when the photo or video was taken, `$P` where.
- **Date** (shown while `$T` is used): how `$T` is written. `YYYY YY MM DD hh mm ss`
  are replaced, anything else is kept: `YYYY-MM-DD hhmmss` (the default), `YYYY-MM`,
  `YYMMDD_hhmmss`.
- **Place** (shown while `$P` is used): how `$P` is written. The words `city`,
  `region`, `country` and `code` (the country's two-letter ISO code: `DE`, `US`) are
  replaced: `city` (the default), `city, country`, `city, code`, `code-region-city`.
- **Start numbers at.**
- "keep extension" (`Alt+E`, on by default): all of it applies to the name without its
  extension.
- "plain letters" (`Alt+A`): letters with accents are written plain in the new names
  (`Kraków` → `Krakow`, `Straße` → `Strasse`), for tools and places that don't take
  them. Other scripts stay as they are.

Colors show where each part comes from, the same in the inputs, the legend and the
preview: the match in the old names (peach), the current name `$&` (green), numbers
(sapphire), regex groups (mauve), dates (orange), places (teal), typed text (yellow). Clashes and
duplicates show in red and block the rename.

**Renaming photos and videos by date.** `Alt+T` puts `$T` into "Rename to", so
`IMG_4711.JPG` becomes `2026-08-27 140355.JPG` with one key and Enter. The date comes
from the photo's EXIF data (JPEG, HEIC, TIFF, PNG, WebP) or, for MP4, MOV and 3GP
videos, from the creation time inside the file; no other tools are needed. Files
without it fall back to their modification date, shown shaded with "file date" in the
preview. Dates repeat (burst shots), so with `$T` a name that is taken gets ` (2)`,
` (3)` instead of blocking the rename.

**And by place.** `Alt+P` adds `$P`: `$T $P` makes `2026-08-27 140355 Berlin.JPG`. The
position comes from the photo's GPS data or a video's location (`©xyz`, as phones write
it). lazyfile looks it up offline, in a list of the world's cities over 15 000 people
built into it (about 400 KB): the nearest city within 30 km, else the region (and
country) of the nearest one within 300 km, else nothing. Nothing is sent anywhere.
Files without a position get no place, marked "no place" in the preview, and the
space or dash around `$P` goes with it. Without a city near, `city` says the region
(`Kansas`), and nothing is said twice (`city, region` in the country: `Brandenburg`).

![Renaming 127 photos by when and where they were taken](docs/screenshots/rename-by-date.png)

**Earlier renames and presets.** `↑` in "Rename to" brings back the renames you ran
before, the whole setup (all fields and switches), newest first; the last 20 are kept
between runs. After them come a few presets: `$T` (when taken), `$T $P ($1)` with the
regex `.*?(\d+)` (date as `YYYY-MM-DD`, place as `city, code`, and the camera's number
kept: `IMG_0381.JPG` becomes `2015-08-14 Kraków, PL (0381).JPG`, unique without
` (2)`), `$nnn $&` (numbered), and spaces to underscores. `↓` goes back toward what you typed. The dialog always opens with the
names as they are (`$&`), so nothing from last time applies by surprise.

`Ctrl+E` instead opens all the names in `$EDITOR`, one per line: change the lines, save
and quit, and lazyfile renames each item to its line (lines can't be added or removed).
Numbers follow the list order. The whole rename is one undo step.

### Search

`Ctrl+F` (commander: `/`) finds files and folders anywhere below the shown folder, as
you type: plain text, fuzzy or regex, with `.gitignore`-style patterns (`*.jpg`,
`build/`). Words after `|` hide what they match, `Tab` searches inside files, and the
sidebar filters the hits by extension or size.

All keys, patterns and settings: **[docs/search.md](docs/search.md)**.

### Key bindings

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
| `collect` | | | Add the selection (or a search's hits, or the command output's paths) to the [collection](#collections) |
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
| `panel` | `ctrl-left` | `ctrl-left` | Two panels: the other list on the left |
| `swap_panel` | `ctrl-right` | `ctrl-right` | Two panels: the other list on the right (`Tab` switches lists) |
| `swap_sides` | `ctrl-x` | `ctrl-x` | Two panels: swap their sides (the active list keeps its folder) |
| `quit` | `Q` | `q` | Quit |
| `index_drive` | | | Count this drive in full and keep an index of it ([Folder sizes](#folder-sizes)) |
| `duplicate` | | | A copy of the focused item beside it, under a name you type |
| `compare` | | | Two panels: compare their folders ([Comparing folders](#comparing-folders)) |
| `config` | | | Open the config file in quick edit; made with every default, commented, when there's none |
| `config_reset` | | | The config file back to the defaults (`u` brings the old one back) |
| `snapshot` | | | A snapshot of the focused folder, written beside it ([Snapshots](#snapshots)) |
| `find_duplicates` | | | Files with the same content in the focused folder (or this one): groups, in the command output ([Preview](#preview)) |
| `journal` | | | What lazyfile did to files: every operation, each path (from → to), how it ended, the newest last, in the command output |
| `zip` | | | Each folder into a zip beside it (checked), the folder to the trash ([Zip](#zipping-folders)) |
| `pack` | | | The selection (files and folders) into one new zip, named as you say, where `C` would copy; the originals stay ([Zip](#zipping-folders)) |
| `extract` | | | Unpack each archive beside it (zip, tar, tar.gz); the archive stays ([Archives](#archives)). Also `:unpack` |
| `unzip` | | | Unpack each archive beside it, then the archive to the trash: the way back from `zip` ([Archives](#archives)) |
| `chmod` | | | Change permissions of the selection: `644`, `+x`, `g-w`, `a+rX`; `-R` everything inside ([Permissions](#permissions)) |

### Command line

`:` opens a command line above the footer, as in vim and ranger. It runs lazyfile's own
commands, and after `!` shell commands.

**lazyfile commands.** Every action in the [table above](#key-bindings) is a command
of the same name: `:trash`, `:hidden`, `:new_folder`. `:` opens the command panel in the
right column (with two panels too). Before you type, it lists **recent**: the last command
you ran, then the ones you run most, the more recent the more they count (kept between
runs), then **here**: those that fit what is focused or selected (`zip` on a
folder, `extract` on an archive, `compare` with two panels), then every command by area
(moving, places, selection, files, archives, two panels, drives, view, reading, mouse),
each with its keys and what it does, and the keys that are no command (`esc`, the mouse,
reading a file). So the panel is also the help. Its **help** section has short pages for what needs
more than a row: `→` (or `Enter`, or a click) opens one in the panel, `↑↓` scroll it, `←`
goes back. They are the files in [`docs/help/`](docs/help/): [two panels](docs/help/two-panels.md),
[the jump list](docs/help/jump-list.md), [archives](docs/help/archives.md),
[renaming](docs/help/renaming.md), [comparing and syncing](docs/help/compare.md),
[snapshots](docs/help/snapshots.md). **`F1` in a mode** (the jump list, a search, renaming,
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

## Preview

- **Where the focused file is too:** every row that holds its content gets a green dot
  after its icon, in both lists: its copies, and the folders they are in. With two panels
  the files of both folders are made known to the duplicate index (in the background), so
  a copy on the other side shows even if you never looked at it.
- **Copies elsewhere:** when a file's content is in another folder too, the facts say
  so in a section "Also in" at the bottom of the preview (each copy's folder, its name on the
  line below, five at most, then how many more); copies on an external drive are left
  out unless the file is on that drive too, and its row in the list gets a `≡`. `:collect_copies` makes
  the file and its copies the collection, to sort out which to keep. lazyfile knows the files you previewed, copied or moved: their sizes and
  hashes (xxh3) are kept in the state folder (`hashes.txt`), checked in the background
  (size first, then the first and last 64 KB, then everything), never over a network.
  Hard links and links are never copies. `duplicates = false` turns it off.
  `:find_duplicates` checks every file in the focused folder (or this one) in the
  background and shows the groups of copies as command output: each group's size, how
  many, and where they are.
- **Archives** (zip and what's built on it, like `.jar`, `.nupkg`, recognized by
  content; tar; `.tar.gz`): format, file count, unpacked size and how much it's packed,
  the extensions and sizes inside (like a folder), and its first level. A tar bigger
  than 512 MB isn't listed (it would have to be read through). `→` goes into one
  ([Archives](#archives)).
- **Markdown** reads like a page: paragraphs joined and wrapped, headings without `#`
  (the top ones underlined), links as underlined text, bullets, task boxes, quotes,
  code blocks highlighted by their language, rules across the width. Images show as
  their alt text. Quick edit (`→` `→`) shows the source, on the line you were reading.
- **Documents** read like Markdown does: HTML (without its scripts and styles; the
  title as a fact), Word (`.docx`), OpenDocument text, spreadsheets and slides (`.odt`,
  `.ods`, `.odp`), PowerPoint (`.pptx`, a heading per slide), Excel (`.xlsx`, the first
  sheet as a table), EPUB (the chapters in order) and RTF. Headings, lists, quotes,
  tables, links, bold and italic stay; with a word count. No external tools needed.
  Old binary formats (`.doc`, `.xls`, `.ppt`) aren't read.
- **Text and code** with syntax highlighting (the first 5000 lines, up to
  `preview_max_bytes`); the mouse wheel over it scrolls it. Binary files as a hex dump of their first
  1 KB, 16 bytes a row where the pane is wide enough (else 8).
- **Images** in the terminal's own graphics (kitty, sixel, iTerm2; in Konsole kitty
  graphics placed directly; otherwise half blocks), with EXIF facts: camera, lens,
  exposure, date taken, GPS. `image_protocol` in the config overrides the detection.
  Photos are turned upright as their EXIF says (phones store them as the sensor saw
  them). HEIC/HEIF (iPhone photos) show when `heif-dec` (libheif; `heif-convert` in
  older versions) or ImageMagick is installed. JPEG 2000 (`.jp2`, `.j2k`, `.jpx`, …)
  is built in; big ones are decoded at a reduced resolution, enough for the preview.
  The neighbors of the focused file are prepared ahead, so moving through a folder of
  pictures doesn't flash.
- **DICOM** (medical images: `.dcm`, or any file with `DICM` at byte 128, as scanners
  write them without an extension) is built in: the picture with the file's own window
  (level and width), the modality and body part, study and series, the date, the bit
  depth and the compression (uncompressed, JPEG, JPEG lossless, JPEG 2000, RLE, deflate;
  not JPEG-LS). Patient names and IDs are never shown. A file with several frames turns
  them like a PDF's pages. No outside program: going through a series is as quick as
  through photos.
- **Previewers of your own**: outside programs named in the config preview what
  lazyfile doesn't know, before its own previews (see [Previewers](#previewers)).
- **PDFs**: a page (needs `pdftoppm`), which one of how many and the title (`pdfinfo`).
  The mouse wheel over it turns pages, as do `↑↓`/`PgUp`/`PgDn` while
  [reading](#reading-a-file) it (`→`); the next page is prepared ahead.
- **Videos**: a frame (needs `ffmpeg`), duration, codec, resolution, frame rate (`ffprobe`).
  Scrub through it: the mouse wheel over the frame, or `↑↓`/`PgUp`/`PgDn` while
  [reading](#reading-a-file) it, steps through 50 positions; a little timeline shows where
  (`━━━━●──── 1:23 / 12:40`). Each step takes ffmpeg a moment (around 0.2 s for HD); the
  next and previous steps are prepared ahead.
- **Folders**: total size and file count of everything below, what is directly inside, what everything below is made of (file
  extensions as a bar, a histogram of file sizes; collected by the folder size scanner on
  the same walk; click an extension or a size to go into the folder and search it for
  those files), the contents.

### Reading a file

`→` on a file (in the search: on a hit, with the cursor at the end of the query) widens
the preview: the list keeps only the
names, the file gets the rest.

| Key | Action |
|---|---|
| `↑` `↓` `PgUp` `PgDn` `Home` `End` | Scroll the file (a PDF: turn pages; a video: step through it; an image: `↑` `↓` go to the previous / next file) |
| `Alt+Z` (vim keys: `w`) | Wrap long lines or not (also in the list and in quick edit) |
| `Shift+↑` `Shift+↓` | The previous / next file, still reading |
| `/` | Find in the text: as you type, the first match from the top line shown; `↓` `↑` the next / previous, `Enter` done, then `n` `N` (`F3` `Shift+F3`) step, `Esc` closes. Each match is a tick in the scrollbar |
| `→` | Edit it ([quick edit](#quick-edit)) |
| `←` `Esc` | Back to the list |

Any other key leaves reading and does what it does in the list (typing filters, `Enter`
opens).

### Quick edit

For small changes to small text files, without leaving lazyfile: while reading a file,
`→` again edits it, from the top line shown. (`E` opens it in your own editor instead;
with `editor = "external"` in the config, `→` does that too.) Coming from a content search (`/`, `Tab`,
a word), the cursor starts on the word where the preview showed it, and the word is
marked wherever it occurs. Long lines wrap, here and in the preview; `Alt+Z` turns that
off and on for both (the choice holds for the session; `wrap` in the config sets the
start). Text files up to 1 MB (`edit_max_bytes`),
UTF-8 only. Colors as in the preview; line numbers on the left, and a bar where lines
changed (peach), were added (green) or removed (red `▔`) since it was opened.

| Key | Action |
|---|---|
| typing, `Enter`, `Backspace`, `Del`, `Tab` | Edit (`Enter` keeps the indentation; `Tab` indents as the file does) |
| `←→↑↓` `PgUp` `PgDn` | Move |
| `Home` / `End` | First non-blank, again: line start / line end |
| `Ctrl+←` `Ctrl+→` | By word |
| `Ctrl+Home` `Ctrl+End` | Start / end of the file |
| `Shift+↑↓`, `Alt+Shift+←→↑↓`, `Shift+Home/End` | Select (Konsole keeps `Shift+←→` for its tabs; where they get through, they select too) |
| `Ctrl+L` / `Ctrl+A` | Select the line (again: the next one too) / everything |
| mouse | Click places the cursor, drag selects, double-click selects a word, the wheel scrolls |
| `Ctrl+C` `Ctrl+X` `Ctrl+V` | Copy, cut, paste (nothing selected: the whole line); the terminal's paste works too |
| `Ctrl+Z` / `Ctrl+Y` `Ctrl+Shift+Z` | Undo / redo inside the editor (a word typed is one step) |
| `Alt+↑↓` | Move the line (or the selected lines) up or down |
| `Ctrl+F` | Find in the file, as you type (case ignored; starts with the selected text). `↓`/`Enter` next, `↑`/`Shift+Enter` previous, `Esc` closes with the place selected. `F3`/`Shift+F3` step on while the bar is closed |
| `Tab` / `Shift+Tab` | With several lines selected: indent them; `Shift+Tab` outdents the line(s) |
| `Ctrl+S` | Save (and keep editing) |
| `Alt+Z` | Wrap long lines / scroll sideways |
| `Esc` | Drops a selection; else done; with unsaved changes it asks: `y` save, `n` discard, other keys keep editing |

Saving is safe: it refuses when the file changed on disk since you opened it, keeps line
endings (LF or CRLF), a missing last newline and a BOM as they were, writes a new file
beside it and renames it over (no half-written file), and keeps the old content so `U`
undoes the save like any other operation (as long as the file wasn't changed since). Old
contents are kept for a month in lazyfile's state folder (`saved/`).

## Files & configuration

| File | |
|---|---|
| `~/.config/lazyfile/config.toml` | Settings (optional) |
| `~/.local/state/lazyfile/undo.json` | The undo stack |
| `~/.local/state/lazyfile/journal.jsonl` | Every file operation, written before it runs |
| `~/.local/state/lazyfile/bookmarks.json` | The bookmarks (made once from `spaces.json` of earlier versions) |
| `~/.local/state/lazyfile/session.json` | The session, written on quit: hidden files shown, the sort, line wrap, the history of visited folders (the last 300; several lazyfiles quitting add theirs to it), the commands run last and the command line's history (merged like the folders), what the compare view lists, two panels (the other list's folder, filter and history, which side is active), the search's hidden list open |
| `~/.local/state/lazyfile/folders.txt` | The folder index: every folder below your home and bookmarks (names and dates, to a depth of 8), for the jump list to find folders by name. Walked in the background when older than six hours, corrected by every folder lazyfile lists; `folder_index = false` turns it off |
| `~/.local/state/lazyfile/collections/` | [The collection](#collections): `collection.collection`, and any you keep there |
| `~/.local/state/lazyfile/hashes.txt` | The duplicate index: files you previewed, copied or moved, with their size, date and hashes, to say where the same content is too |
| `~/.cache/lazyfile/sizes.json` | Folder sizes |

(On macOS and Windows these live in the platform's usual folders.)

`:config` opens the config file in quick edit; when there's none yet it's made first,
with every setting at its default and a comment each (the example below).
`:config_reset` writes that default over it, saved like a quick edit: `u` brings the
old file back. Settings apply at the next start.

lazyfile starts in the folder you start it in (or the one given), not where it was
left; that folder is the first step back (`Alt+←`). Toggles you change win over the
config from then on: `show_hidden` in the config is where a fresh session starts.
Delete `session.json` to start fresh.

```toml
# ~/.config/lazyfile/config.toml — every setting is optional; these are the defaults
# (:config opens this file, :config_reset writes it again)
icons = "nerd"            # "nerd", "emoji" or "ascii"
show_hidden = true
keyboard_layout = "us"    # what Shift+1…9 and the key above Tab type: "us", "uk", "de", "ch", "fr", or nine characters
folder_sizes = true
scan_network = false      # also count folders on network and FUSE mounts
preview_max_bytes = 262144
image_protocol = "auto"   # "kitty-direct", "kitty", "sixel", "iterm2", "halfblocks", "none"
size_format = "magnitude" # or "bytes"
search_max_entries = 2000000   # paths the search lists at most
drive_roots = []          # where drives are mounted; empty: /run/media/$USER, /media, /mnt (Windows: the drive letters)
mount_phones = true       # mount iPhones/iPads plugged in (needs ifuse) and list them as drives
start_in = "last"          # started without a folder: "last" (where you left it) or "here" (the shell's folder)
drive_low_free = 0.15     # free space below this share is drawn peach, below a third of it red
index = []                # drives that get an index (names or mount points, * for anything)
search_hide = []          # hidden in every search, counted: "obj/" (everywhere), "~/.claude/" (that place)
search_skip = [".git", "node_modules"]  # folder names the search never reads (no counts)
folder_index = true       # the jump list finds folders by name, from an index of home and the bookmarks
folder_index_skip = ["node_modules", "target", "obj", "build", "dist", "__pycache__", "venv", "AppData", "Library"]  # never walked into (nor hidden folders)
duplicates = true         # say when a previewed file's content is in another folder too (hashes kept in the state folder)
confirm_trash = "folders" # the trash asks first for: "folders" (with a file below; and several items), "multiple", "always"
edit_max_bytes = 1048576  # quick edit opens text files up to this size
wrap = true               # long lines wrap in the preview and quick edit (Alt+Z toggles)
keys = "commander"        # typing filters, commands on Shift; "vim": h j k l, / filters; "vim-direct": d m c r n t without Shift too
editor = "quick"          # → on a file being read: "quick" edit, or "external" (below)
editor_command = ""       # the editor for E (and editor = "external"); empty: $VISUAL, $EDITOR, vi
unbind = []               # built-in keys taken away, e.g. ["d"]
size_underline = true     # bytes: underline the first digit of each group of three
size_bars = true          # a bar beside each size, against the folder's biggest item
git = true                # in a git repository: change marks, ignored dimmed, the branch
permission_marks = true   # after a name: (read-only), (no access), (executable), (set-uid), …
keyboard_guard_ms = 500   # two different weighty commands this fast (ms): the second is held back; 0: off
transitions = true        # folders slide in and out; panels ease into place when the layout changes
transition_ms = 100       # how long going into a folder takes; panels take 1.5 times as long

# Outside programs that preview files (before the built-in previews), e.g. camera RAW:
# [[previewers]]
# name = "RAW"
# match = ["*.cr3", "*.nef", "*.arw"]
# command = ["exiftool", "-b", "-PreviewImage", "{path}"]
# output = "image-stdout"

[bindings]                # keys of your own: action = "key" or ["key", …] (see Key bindings)
```

## Development

```sh
cargo build --release
cargo test --release
cargo build --profile dist   # as published: fat LTO, about 8 MB, slower to build
```

| File | Role |
|---|---|
| `src/main.rs` | Arguments, terminal setup, event loop, `$EDITOR` |
| `build.rs` | Puts the syntax set together at build time (syntect's and `src/syntaxes/`) |
| `src/app/mod.rs` | State, keys, modes, selection, wiring of the workers |
| `src/app/folder.rs` | Listing a folder, reloading, watching it, moving between folders |
| `src/app/messages.rs` | What the workers send back, the tick |
| `src/app/operations.rs` | File operations, asking first where it matters |
| `src/app/keys.rs` | Keys: the two schemes, each mode's keys, the keyboard guard |
| `src/app/history.rs` | The folder history (Alt+← →) and the jump list (`` ` ``) |
| `src/app/panels.rs` | Two panels |
| `src/app/mouse.rs` | Clicks, the wheel, drags |
| `src/app/tests.rs` | The app's tests |
| `src/ui/mod.rs` | Rendering: the layout, the frame, shared helpers |
| `src/ui/list.rs` | The list: rows, names, sizes, size bars, the folder transition |
| `src/ui/preview_view.rs`, `stats.rs` | The preview; extension and size charts |
| `src/ui/sidebar.rs`, `panels.rs` | The selection beside a search; the other list, the jump list |
| `src/ui/compare_view.rs`, `search_view.rs`, `editor_view.rs` | Compare, search, quick edit |
| `src/ui/footer.rs`, `command_line.rs`, `dialogs.rs` | The footer and inputs; the command line; dialogs, toasts, help |
| `src/ops.rs` | File operations, journal, undo (the trash behind a trait) |
| `src/listing.rs` | Reading and sorting a folder |
| `src/filter.rs` | The quick filter |
| `src/search.rs` | Recursive search |
| `src/rename.rs` | Multi-rename rules |
| `src/bookmarks.rs` | Bookmarks: your order, your numbers, the place inside |
| `src/sizes.rs` | Folder size scanner and cache |
| `src/preview.rs` | Preview worker |
| `src/previewers.rs` | Previewers: outside programs from the config |
| `src/kitty.rs` | Images placed directly with kitty graphics (Konsole) |
| `src/dates.rs` | Date text and fading |
| `src/input.rs` | One-line text field |
| `src/config.rs` | Config file |
| `src/theme.rs` | Colors (Catppuccin Mocha) and icons |

Tests run in temporary folders and use a folder in place of the system trash; they
never touch your files.

`lazyfile --dump=120x30 [FOLDER] --keys "…"` renders one frame as text (for checking
layouts without a terminal).

## License

[MIT](LICENSE)

The place names for renaming by place come from [GeoNames](https://www.geonames.org/)
(CC BY 4.0): cities over 15 000 people, their regions and countries, in
`data/places.tsv.gz`, made by `tools/places.py`.
