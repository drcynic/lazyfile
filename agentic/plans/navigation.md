# Plan: the navigation panel, the folder index and the move picker

Goal: one navigation panel on the left for both going somewhere and sending files
somewhere. You type part of a folder's name ("new") and get the folders that
matter, ranked. You drill into one with miller columns and confirm. Sorting a file into
the right folder becomes `M`, a few letters, Enter.

Written 2026-12-19. Part of [sorting-workflow.md](sorting-workflow.md); grows the jump
list from [jump.md](jump.md).

## Why

- Sorting a file in today takes Tab to the other list, the jump list, drilling down, Tab
  and `M`. You usually know *roughly* where the file goes ("somewhere under a folder
  with 'new' in its name") but not the path.
- 90 % of the file system never matters (system folders, programs, caches, the trash).
  The rest can be inferred from `~`, the bookmarks and where you have been.
- The jump list already filters bookmarks, drives and recent folders. It is the start of
  this panel, but it only knows folders you have visited or bookmarked.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| One panel, several verbs | The jump list and the move picker are the same panel. Its title says the verb: "Go to…", "Move xyz.pdf to…", "Copy 3 items to…". Only what Enter does changes | One thing to learn; you always see what Enter will do |
| Where | An optional panel on the **left**, sliding in from the left edge; the lists move right. It marks which list it acts for (title, frame color) | Left is "where" ([layout.md](layout.md)). A fixed place is learned once. Moves the jump list from the right, where [jump.md](jump.md) put it |
| Keys | `` ` `` opens it to go (as now). `M` / `C` with something to move open it to move or copy. In two-panel mode `M` / `C` still move to the other list directly | M/C target picking returns, but inside the flow, not as a mode of its own. With two panels the target is already chosen |
| Typing | Filters and **extends**: besides bookmarks, drives and recent folders, folders from the folder index that match, ranked. About 10 shown | You don't have to have been there |
| Ranking | Multiplicative scores, as in TiXL's [SymbolFilter](https://github.com/tixl3d/tixl/blob/main/Editor/UiModel/Helpers/SymbolFilter.cs): the name equals the query (×8.6), starts with it (×8.5), contains it (×8.4); initials match (`pp` → `private-projects`, ×4); a bookmark or `~` is near (closer is better); recently visited or used as a target (strong); recently changed (weak); hidden or `_`/`.`-prefixed (×0.1). The weights are logged in debug builds for tuning | Proven in practice; easy to tune factor by factor |
| Shared scorer | The same scorer ranks the command panel ([commands.md](commands.md)) | One way of filtering everywhere |
| Drilling | `↑↓` pick a folder; `→` drills into it, showing its subfolders in a column beside it (miller columns); `←` back up; Enter confirms the verb on the folder under the cursor | Ranking finds the area; drilling finds the exact folder |
| New folder | `N` in the panel creates a subfolder under the cursor and focuses it | The destination often doesn't exist yet |
| Open instead | A key opens the folder under the cursor as the other list instead of doing the verb (as `→` opens the jump entry in the other list now; the key changes since `→` drills) | Sometimes you want to look before moving |
| Folder index | A background walk from `~` and every bookmark: folders only, depth-limited, skipping hidden folders, system folders, caches and build output (`.git`, `node_modules`, `target`, the trash…, a config list with defaults). Kept in the state folder, refreshed while idle and corrected by every folder lazyfile reads | Finding folders you haven't visited, without walking the disk while typing |
| Never blocks | The panel ranks what the index has; a missing or stale index only means fewer matches | The UI never waits on the disk |

## Stages

- [x] 1. Prototype the ranking: the scorer over the existing jump rows plus a one-off walk
      of `~` and the bookmarks; try it on real folders and tune the weights before
      building the rest. **Prototype before shipping.**
      Built: `src/rank.rs`. `text(name, typed)`: equals 8.6, starts 8.5, a word starts
      8.45 (words split at `-_. ` and small→capital), contains 8.4, initials 4, letters in
      order 1. `folder(depth, visited, changed_lately, hidden)`: 1/(1 + 0.25·depth below
      home or a bookmark; 12 when below neither), visited ×3…×6 (newer stronger), changed
      within a month ×1.2, hidden or `_` ×0.1. The command panel ranks with it already.
      **Not done: tuning on real folders.** The weights are first guesses, written so each
      can be changed alone; try them on your folders (stage 3 shows them) and adjust.
- [x] 2. The folder index: background walk, skip list (config, defaults), saved and
      refreshed, corrected by reads. Tests in a temp dir.
      Built: `src/folders.rs`, `FolderIndex` (folder → date, when walked). Roots: home
      and the bookmarks outside it. Assumptions for the open questions: depth 8, at most
      300 000 folders, drives only when bookmarked, its own file rather than `index.rs`
      (that one keeps files per file system; this is folders only, small, always on).
      Kept as text in the state folder (`folders.txt`). At start a worker reads it and
      walks again when older than 6 hours (checked every 10 minutes while running).
      Every listing under a root corrects it (subfolders gone are dropped with all below
      them); saved on quit when corrected. Config: `folder_index = true`,
      `folder_index_skip` (build output, caches, `AppData`, `Library`; hidden folders
      always). The tests never walk: without a file (`Env::folders: None`) nothing
      starts.
- [x] 3. The panel on the left (needs [layout.md](layout.md) stage 2): the jump list moves
      there; matches from the index; the shared scorer.
      Built: `layout()` puts `PanelId::Jump` in the left column (where the sidebar goes
      while searching; its own animator slot, so it grows from the window's left edge).
      The preview stays: with one list it gives way when the list would get under 40
      columns; with two panels the lists keep 60. The command panel keeps the right
      column. The title says the verb ("Go to"; with two panels "· left list" / "· right
      list"). Typing adds a "found" section (`JumpKind::Found`): the folder index's ten
      best matches by `FolderIndex::matching` (folders gone from the disk left out),
      cached per filter (`App::found`). Bookmarks, drives and recent folders still filter
      as before (the quick filter's matching), not by the scorer: their order is yours.
- [x] 4. Verbs: `M` / `C` open it to move or copy (one panel); the title says the verb and
      what; Enter does it (journaled, as every move).
      Built: `History::send: Option<Send {moving, sources}>`, set by `move_or_copy` when
      the selection is here or there is only the focused item (the open question on
      "here" vs the picker answered as suggested: selected elsewhere → here, as before).
      Title "Move photo.jpg to" / "Copy 3 items to", peach for move, green for copy;
      footer "enter move here", "1-9 move there". Enter: back where it was opened, then
      `transfer_paths` (journaled, conflicts asked). A bookmark's row and digit send to
      its own folder, not to where you were in it (predictable when sorting). The list
      still shows each folder as the cursor moves, so you see what's in the target.
      Two panels: `M` / `C` still go to the other list; the panel never opens for them
      (assumption for the open question: change the other list first).
- [x] 5. Drilling with miller columns, `N` new folder, open as the other list.
      Built: `History::drill` (a stack of `Drill {dir, filter, cursor}`). Assumption for
      "miller columns' width": the panel keeps its width and shows one column, the folder
      gone into (`JumpKind::Drilled`, first row) and its subfolders (`JumpKind::Sub`,
      under "inside", names only); the file list beside already shows the folder under
      the cursor, so it is the next column. `→` deeper, `←` back (filter and cursor
      restored, the cursor on the folder left). Digits filter while inside (years).
      New folder: `F7` / `Ctrl+N`, not `N` (plain letters and Shift+letters go into the
      filter); the list waits in `App::jump_parked`, the folder is made by the quick lane
      (`Request::Create`, journaled), and the list comes back inside it. "Open instead":
      `Ctrl+→`, as `Ctrl+→` in the list opens the other list (answers the open question;
      Tab stays path completion, Shift+Enter is unreliable).
      Revised after trying it (2026-12-19): the folder gone into is the heading, with the
      search row under it and its subfolders hanging from tree lines (no "inside"
      section); the cursor starts on the first subfolder, `↑` reaches the folder itself
      (Enter there picks it, needed when moving). The focused row has an orange mark and
      says how many folders `→` shows ("→ 2 folders", local drives only).
- [x] 6. README, CHANGELOG; [jump.md](jump.md) and [target-panel.md](target-panel.md) updated.
      Built: README, CHANGELOG and `docs/help/jump-list.md` were updated with each stage;
      jump.md and target-panel.md point here. Not done: tuning the weights on real
      folders (stage 1) and the debug log of the weights: both need your folders.

## Open questions

- **The "open instead" key:** Tab (the other list), or Shift+Enter (which many
  terminals send as Enter)?
- **How deep the index walks:** a fixed depth (6?) or a folder count limit per root?
- **Drives:** are external drives indexed too, or only when bookmarked?
- **Miller columns' width:** the panel widens while drilling (a column per level), or
  scrolls with a fixed width?
- **`M` today means "move the selection here"** (when it was selected in another folder).
  Which wins when there is a selection elsewhere: "here" (as now) or the picker? Maybe:
  selected items all in this folder → the picker; selected elsewhere → here.
- **Reuse `index.rs`?** The drive index (opt-in, per file system) already stores
  folders. The folder index is a different scope (folders only, from `~` and bookmarks,
  always on), but the file format and the correcting-by-reads could be shared.
- **Two panels:** does `M` with two panels ever open the panel (for a target that isn't
  the other list), or is that always "change the other list first"?
