# Plan: bookmarks and the jump popup (spaces and the sidebar go)

Goal: keep what spaces did well (reaching a place with a single key, switching between
places quickly) and drop what didn't work. In their place: bookmarks you number
yourself, a jump popup that you filter by typing (like Total Commander's Ctrl+D hotlist), and
no sidebar.

Written 2026-12-18 from a design talk with the user. Stages 1 to 5 built, most of 6 with 4.

> **Grown on** (2026-12-19) by [navigation.md](navigation.md): the jump list moved to a
> column on the left, finds folders from a folder index, is the move / copy picker for
> `M` / `C` with one panel, and goes into folders with `→` (opening as the other list
> moved to `Ctrl+→`). The decisions below are kept; where they differ, navigation.md wins.

## Why spaces go

Spaces did three jobs at once: bookmarks, recent places (with the place inside each),
and move targets. What happened in daily use:

- **Numbers drift.** A space comes from use and takes the slot of the least recently used
  unpinned one; drives borrow numbers counting down from 9. So a digit's meaning
  changes, and you have to look before pressing it (`8` for `C:`). Reordering and
  managing slots became work of its own.
- **Shift+digit moves files.** In the vim scheme, `1` goes to a space and `Shift+1` moves the selection there.
  The hand reaches for Shift+1 to *go*, and moves files by accident: a dangerous action
  on a key that you had learned to press for a harmless one.
- **Moving into a space is rare.** Two-panel mode (`Tab`, then `m`/`c`) replaced it almost
  completely.
- **The sidebar doesn't pay for its space.** Seeing the spaces all the time isn't needed.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Bookmarks | A list of folders in an order you choose. A bookmark exists only because you added it; nothing is added by use, nothing is replaced | Stable: no slot management, no surprises |
| Numbers | You give a bookmark a number (1…9) or leave it without one. A number never moves unless you move it. Drives get no number by themselves | The digit is worth having only if you can press it without looking |
| Going to a bookmark | `Shift+1…9`, in both schemes. Plain digits do nothing in the vim scheme (free for counts later) | One key per command (see below). `Shift+digit` already went to a space in the commander scheme; in the vim scheme it used to move, and now it does what the hand expected |
| Jump popup | `` ` `` (the key above Tab, left of 1; `^` on a German keycap) opens it, in both schemes. Nothing else does | Easy to find blind, next to the digits (`` ` `` `1`); no one types a backtick into a file filter. Ctrl+D is taken (half a page down in vim; word selection in the quick-edit plan). `q` is quit |
| In the popup | Letters filter (by name and path), digits jump to the numbered bookmark, `↑↓` move, `Enter` goes, `→` opens the entry in the other list (two-panel mode), `Esc` closes | The user filters; digits are never searched for, so they can jump |
| Popup sections | Bookmarks (your order), Drives, Recent folders (by use, no numbers, never mixed into the bookmarks) | Recent folders keep "switch between places quickly" without slot stress |
| Popup = the history list, grown | The popup is the existing Alt+↓ history list (`app/history.rs`, `Mode::History`) with bookmarks and drives added above it. Recent folders *are* that history (kept between runs in the session file, folders just made first). A typed path still works (`~/Doc/`, `Tab` completes): that is the drilldown. `Alt+↓` stops opening it (one key per command) | Filtering, typed paths and the history already exist; a second list beside it would duplicate them |
| Previous place | `-` goes to the folder you were in before, and again back (like `cd -`), in the vim scheme. In the commander scheme `-` goes into the filter (names have dashes), so there it needs another key (open question) | Faster than walking the history with `H`/`Alt+←` for bouncing between two places |
| Acts on | The active list. In two-panel mode: `Tab`, `` ` ``, `1` jumps the other list | One rule |
| Place inside | A bookmark remembers where you were inside it: the first jump goes back there, a jump while already in it goes to the bookmark's folder | What spaces did well, kept |
| Moving into a bookmark | No key. Moving and copying are done in two-panel mode (`m`/`c`) | Rare, and it was the source of accidents |
| M / C target picking | Dropped (2026-12-18): M and C no longer open the history list to pick a target | Two panels cover it; one way to move |
| One key per command | No second key for the same thing in either scheme (no Ctrl+D beside `` ` ``, no plain digit beside Shift+digit). The two key schemes are not aliases: the vim scheme translates into the commander keys, so there is still one set of commands underneath | Every alias doubles docs, help and conflicts; it will bite later |
| Sidebar | Goes. If a real use turns up later, it can come back for that | Two panels and the preview get the width |
| Drives | Listed in the popup (name, free space, read-only); eject from there. A newly plugged-in drive shows a short message | They no longer need the sidebar |
| Free space | The free space of the drive the folder is on moves into the status line (colors as now, `drive_low_free`) | Was at the bottom of the sidebar |
| Selection box | Below the active list, **shown only while something selected is out of sight** (in a folder that no visible list shows). Title in the separator line: `Selection ── 123 files · 4.2 GB`. About 10 lines at most; one row per folder (with count) when the files wouldn't fit, else one row per file | Selecting and acting right away needs no box: the list *is* the selection. The box helps exactly when collecting across folders, or when the yellow frame says something is still selected elsewhere |
| Selection as a folder (later) | Not in this plan's stages: stepping into the box could show the selection as a virtual folder (like browsing into an archive), where you take items out, rename and sort them | The user's idea; only once the box exists and stepping in is missed |
| Selection box in two panels | Only under the active list; follows `Tab` | A second box would repeat the first |
| Yellow frame | Stays while anything is selected | The hint that something is selected, also when the box is hidden |
| Migration | Pinned spaces become bookmarks, keeping their numbers. Unpinned spaces become recent folders. Their "place inside" carries over | Nothing learned is lost |

## Stages

- [x] 1. Bookmarks model: a `bookmarks` module (folder, optional number, place inside,
      order), saved in the state folder; migration from the spaces file. Tests for
      numbering, reordering, removing, renamed and moved folders (as `Spaces::moved`),
      migration.
      Built: `src/bookmarks.rs` (`Bookmarks`: `list` in your order, `add`, `remove` /
      `undo_remove` (number back unless taken meanwhile), `shift` (the number goes
      along), `set_key` (takes the number from another, returns it), `rename` (own name,
      empty = the folder's), `visit`, `moved`, `containing`, `by_key`). Saved as
      `bookmarks.json` beside `spaces.json`; a hand-edited file is tidied (one bookmark
      per folder, each number once, 1…9). Without a bookmarks file, the spaces file is
      read once: pinned spaces become bookmarks with their numbers and place inside, the
      unpinned ones go into the folder history (old end, in order of use), and the
      bookmarks file is written. The app loads it and keeps `visit` / `moved` going
      beside the spaces.
- [x] 2. Jump popup, grown from the Alt+↓ history list: `` ` `` opens it (`Alt+↓` no
      longer does); filter and typed paths as now, digits, `↑↓`, `Enter`, `→` (other
      list), `Esc`; bookmarks and drives above the history; managing bookmarks from it.
      Built: `App::jump_rows` (`JumpRow`, `JumpKind`: Here, Bookmark(i), Drive, Recent,
      Typed); the filter matches the path and the shown name; drawn with headings
      (bookmarks, drives, recent) and a number column. Keys: digits jump (`jump_to_key`:
      back to the place inside, already in it: the root), Shift+digit numbers the row
      (a non-bookmark becomes one), `Insert` adds, `Shift+↑↓` reorders (only without a
      filter), `F2` names it (the input line, `InputKind::BookmarkName`; the popup opens
      again on it), `Del` removes, `Ctrl+Z` brings it back, `` ` `` closes, `→` opens it as
      the other list (also a typed path with two panels). In a typed path digits and
      Shift+digits type; `/` `.` `~` at the start never number a row (`/` is Shift+7 on
      German layouts). Also done here, from stage 3: M / C target picking dropped (M / C
      with nothing to bring here say how), and the `move → folder/` footer offer.
      The spaces picker (`Shift+Tab`) stays until stage 4, where drives and eject move
      into the popup. Outside the popup, digits still go to spaces until stage 3.
- [x] 3. Keys: `Shift+1…9` goes to a bookmark in both schemes; `-` previous place (vim); drop moving to a space
      (`Shift+digit` in vim, the picker's `m`/`c`), `Ctrl+Shift+digit` copy onto a drive, and plain digits in the vim scheme. Footer and help.
      Built: Shift+digit (the layout's shifted character, or the digit with Shift
      reported) calls `jump_to_key` in both schemes; plain digits in vim only say where
      the bookmarks are (free for counts later); `-` is `previous_place` (the newest
      folder in the history that isn't this one; a jump, so pressing it again comes back).
      Gone: `send_to_space`, `Mode::ConfirmSend`, `ask_send`, the flights and their
      landing glow, `Alt+digit` to a space, the picker's `m`/`c` (its digits, `e` and
      Shift+digit still act on spaces until stage 4). Keymap actions `space_N` are
      `bookmark_N` (`Target::Bookmark`); old names in configs are read as the new ones.
      Before stage 3: a doubled backtick within 100 ms counts once (`backtick_echo`), for
      US-International's dead key.
- [x] 4. Drop the sidebar: drives into the popup (eject there), free space into the
      status line, the message for a newly plugged-in drive, the line that joined a space
      to the list goes. The two panels and the preview take the width.
      Built: the sidebar shows only while searching (the search's filters, then the
      selection), so the selection list is out of sight elsewhere until stage 5 (the
      yellow frame and "N selected in M folders" stay). Drive rows in the jump list show
      the free space (peach/red as it runs low, `read-only`); `Del` on one ejects it and
      closes the list. The free space of the drive you're on was already on the list's
      bottom frame: that is the "status line". "X plugged in (` lists it)" for a drive
      that wasn't there in the first list (internal disks never). The jump list's column
      is a third of the width (32 to 64). Spaces went with it, since nothing else used
      them: `spaces.rs`, the picker, the drives' borrowed numbers (`Drive::slot`), folders
      becoming spaces by use (`touch_after`, the pulse), the sidebar's spaces/drives code.
      `W` bookmarks (at the end, no number). Keymap: `pin` → `bookmark`, `history` → `jump`
      (old names mapped), `spaces` dropped. `spaces_recent` is read and ignored so old
      configs still load.
      After: the jump list moved to the right, in the preview's column (one list or both
      of two panels stay; with two it no longer takes the other list's place), framed
      like the lists.
      Later moved again, to the left ([navigation.md](navigation.md) stage 3).
- [x] 5. Selection box below the active list, with the out-of-sight rule, the row per
      folder, the height limit.
      Built: `ui/sidebar.rs` (`selection_out_of_sight`, `selection_box_height`,
      `draw_selection_box`). Out of sight = a selected item whose folder is neither the
      shown one nor the other list's (while two panels show); folder-level, so items
      scrolled off in the shown folder don't count. A yellow frame, ` Selection ` on the
      left of the top line, `N items · size` on the right. One row per item (name, folder
      dimmed on the right) when all fit, else one per folder with its count, `… N more
      folders` last. At most 8 rows inside (10 with the frame), at most a third of the
      column, none below 12 rows or while reading or searching (the search's sidebar
      keeps its own selection list). A click on an item row goes to its folder, on it;
      on a folder row, there. The list's height changes when the box comes and goes
      (only when changing folders or selecting): kept that way until it bothers.
- [ ] 6. Remove spaces: done with stage 4 in the code, README and CHANGELOG. Left: the plans that
      mention spaces (`drives.md`, `two-panels.md`, `target-panel.md`, `keymap.md`,
      `lazyfile.md`).

**2026-12-19:** the jump list moves to the left and grows into the navigation panel and
move picker: see [navigation.md](navigation.md). The selection as a folder is part of
[collections.md](collections.md).

## Open questions

- **The Tab transition** (switching lists) needs tweaking, eased like going into and out
  of a folder: now in [layout.md](layout.md) (2026-12-19).
- ~~Bookmarking the shown folder from the list~~: `W` (stage 4).
- ~~Eject key in the popup~~: `Del` on a drive (stage 4); "remove" on a bookmark.
- **Previous place in the commander scheme:** `-` is a filter character there. Which key?
- **The selection box's height:** it changes the list's height when it appears or
  disappears (when you change folders, never while moving the cursor). Needs trying; the
  fallback: keep its space while a selection exists, showing only the title line while
  everything selected is visible.
- **Expanding the selection box, stepping into it:** maybe not needed at all; see
  "Selection as a folder".
