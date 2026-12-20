# Two panels, comparing, snapshots

## Two panels

`Tab` opens a second list in the focused folder (on a file: this folder), on the side it
was when two panels were last closed (at first on the right). `Ctrl+←` on a folder opens
it as a second, narrow list on the left, `Ctrl+→` on the right; on a file, the second
list opens where it was last. The list you're in stays active and wide; its cursor row
is brighter, the narrow list's only a faint bar. Selected items keep a yellow dot before
their icon in the narrow list, so a selection stays in sight from the other side.

| Key | |
|---|---|
| `Tab` | switch lists (each keeps its folder, cursor, filter and history) |
| `m` `c` | move or copy the selection (or the focused item) to the other list |
| `Ctrl+←` `Ctrl+→` | the folder goes the way the arrow points. Toward the other list: the focused folder opens there (on a file: the folder you're in). Toward your own list: it opens the other list's folder. Nothing moves, the active list stays active |
| `Ctrl+X` | swap the sides |
| `Ctrl+→` in the [jump list](../README.md#jump-list) | open the folder under the cursor as the other list |
| `Esc` | back to one panel (after clearing the filter and the selection) |

A click on the narrow list switches to it; the wheel scrolls it. The footer says where
`m` goes (`m move → exports`). A selection made elsewhere (on the other side, or before
you came here) comes into the list you're in instead: select on one side, `Tab`, `c`
(the footer says `copy here`). The jump list and `Shift+1…9` act on the active list.
The two panels step aside while reading a file or searching.

## Comparing folders

`:compare` (with two panels) compares the two folders all the way down, in a view of
its own. The list fills in as pairs are found; the bottom rule says how far it got (the
share of the two folders' bytes, once their sizes are counted) and the time left at the
rate so far, and choosing and syncing wait until it's done.

- **A selection** narrows it: one folder selected on each side compares those two
  (whatever their names: `mp3/` against `_mp3/`); else a side with items selected in its
  folder is only those, and the title says so (`mp3 (3 selected)`). A side without a
  selection is compared whole.
- **Left out:** the folders the system keeps on a drive (`.Spotlight-V100`, `.Trashes`,
  `.Trash-*`, `$RECYCLE.BIN`, `System Volume Information`, …: `compare_skip` in the
  [config](config.md)) and those in `search_skip`; the bottom rule counts them
  (`skipped 3`). By content, when that's more
than a minute, it points to `b` (by size and date: nothing read).

![Comparing two builds](screenshots/compare.png)

| Mark | Means |
|---|---|
| `▶` `◀` | only on the left, only on the right |
| `≠▶` `◀≠` | different, newer on the left, on the right |
| `≠` | different, neither newer |
| `=` | the same (shown with `f`) |
| `↗` `↘` `↖` `↙` | moved: the other half is up or down (fainter when probable or partly moved) |
| `≈` `≈▶` `◀≈` | renamed in its folder: old name left, new name right |

- **By content** (the default): files of the same size are read and compared byte by
  byte. `b` switches to **by size and date**: nothing is read, for slow drives and
  phones.
- Dates 2 s apart, or whole hours apart with the same size, count as the same (FAT,
  time zones).
- **Moved files.** A file only on one side may be on the other side under another
  path. Files of the same size are matched by content (each read at most once, and only
  when its size is on the other side too); another name counts only from 128 bytes on,
  and only when few files have that size. By size and date, only the same name, size
  and date count, as a probable move. A teal line joins the two halves through the
  middle, ending in an arrow at the right half: `→` it became that row (renamed, or moved
  whole), `⇥` it went inside it (into a folder there); the facts say where the other is ("moved: on the right as docs/report.txt"),
  and `Tab` jumps there and back. A folder that moved is one link to where most of its
  files went ("all 412 files on the right in archive/photos/", or "partly moved: 312 of
  412"). The bottom rule counts them (`↘ 3 moved`).
- The side shows what differs inside the focused pair: text line by line with the
  changed words marked, other files as a hex dump of the differing bytes. `→` widens
  it to read.

| Key | |
|---|---|
| `↑` `↓`, wheel | move through the pairs |
| `→` | read the differences (`Shift+↑↓` the next pair, `←` back) |
| `f` | list: changed and new, all, only changed, moved (kept; an empty list says what the others hold: `No changed files. f switches the view: 2 new · 15 moved`) |
| `b` | by content, or by size and date |
| `]` `[` | only the rows going to the right, or to the left (again: both); said in the bottom rule (`only ▶`) |
| `F5` | compare again |
| `w` | wrap long lines |
| `Ctrl+X` | swap sides |
| `Esc` `←` `Backspace` | back to the two panels |

### Syncing

Choose rows, check, go:

| Key | |
|---|---|
| `Space` | choose the row (or not), move on |
| `a` | choose every row that can go (again: none) |
| `>` `<` | set the direction |
| `c` | sync: shows the totals and asks once; `y` copies |

- A side on a drive mounted read-only says so in the title (`mp3 (read-only)`): nothing is
  proposed towards it, and `<` / `>` towards it say why.
- The proposed direction is the newer file, or the one on one side only. Files that
  differ with neither newer have none until you set it.
- What gets replaced goes to the trash first. Dates are kept. A file changed since the
  comparison stops the sync before anything is overwritten.
- A moved row isn't new, and nothing is proposed for it: copying it across would make
  a duplicate. `>` and `<` sync it by **moving** instead: `>` moves the right one to
  where the left one is, `<` the left one to where the right one is (the folders it goes
  into made). A moved folder goes as one move; one that only partly moved is copied as
  before. Undo takes the moves back too, and removes the folders made for them.
- It's one undo step: `u` undoes the whole sync.
- Nothing is ever deleted to make two folders match.

## Snapshots

A snapshot records what a folder holds: every file's name, size, date and checksum, not
the contents. Send one, and compare it against a live folder later. For example, to
see what differs between someone's installation and yours.

- **Take one:** `:snapshot` on a folder writes `<folder>-<date>-<time>.ncdu.json` into the
  shown folder. From a shell: `lazyfile snapshot ~/apps/some-app` (`-o file` names it).
- **Of a selection:** with items selected, `:snapshot` writes one snapshot of them: it
  stands in the deepest folder holding them all and is named after it, with only the
  selected items inside (and the folders on the way to them, when they're in different
  folders). One selected folder is its own snapshot. The selection may be elsewhere: on a
  read-only drive, select there, go to a folder you can write into (`~/Desktop`) and take
  it there. Compared against the whole live folder later, what wasn't selected shows as
  only on one side.
- **Open one:** `→` goes into it like into a folder, read-only.
- **Compare:** with a snapshot in one panel, `:compare` checks files by checksum.
  Syncing is off.
- **The format** is ncdu's JSON export with an `xxh3` checksum per file, so `ncdu -f` and
  `gdu -f` open it too, and lazyfile opens their exports (compared by size and date).
  XXH3 shows that a file changed; it isn't made to resist deliberate forgery.
