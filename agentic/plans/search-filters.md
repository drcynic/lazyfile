# Plan: commander wildcards and hiding junk in the search

From issue #16 (2026-12-15): `*.obj`, `someFolder*/*.obj` as in Total Commander; search
results cluttered with build output, wanting a quick way to cut whole folders out,
"like uBlock Origin's element picker", pinned at the top, maybe collapsible.

## Where we are

- `/` (and `Ctrl+F`) list everything below the folder; the query matches the path
  relative to it. Plain words: every word appears somewhere in the path (any case).
- Words with `*` or `?` become regexes (`patterns`), but `*` is `.*`: it crosses `/`
  and the pattern isn't anchored. `*.obj` also finds `textures.obj.bak/notes.txt`;
  `someFolder*/*.obj` doesn't mean "a file in a folder".
- The walk skips `.git` and `node_modules` (`search::SKIP`), hidden names unless shown.
- Filters by extension and size (clicks on the sidebar summary) narrow the hits.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Syntax | gitignore's pattern syntax (the user's suggestion), with one change for searching: no `/`: a name at any depth; trailing `/`: folders only; `**`: any number of folders; leading `/`: anchored at the search folder. The change: a `/` in the middle doesn't anchor (gitignore anchors `a/*.obj` at the root; a search looks anywhere below, so it matches at any depth) | A standard many know, and Total Commander's meaning agrees with it; the same matcher can read `.gitignore` files later |
| Wildcard words | A word with `*` or `?` matches a whole name: `*` is any run of characters within one name (not `/`), `?` one character. `*.obj`: names ending in `.obj`; `pro*t`: starting with "pro" and ending in "t" | Total Commander's meaning, what the issue asks; plain words stay "contains" (the fast path) |
| With `/` | A word with `/` matches the end of the path, name by name: `someFolder*/*.obj` is a `.obj` file directly in a folder starting with "someFolder", at any depth; `/src/*.obj` only right below the search folder; `**` crosses folders (`src/**/*.obj`, zero or more levels); `build/` matches folders only | Commander's `folder\*.ext`; gitignore's `/` and `**` |
| Exclusions in the query | ` \| ` splits the query: words after it hide what they match. `*.obj \| build/ bin/`: a word ending in `/` hides folders of that name (and all below); other words hide matching names (`\| *.tmp`) | Total Commander's own syntax (`*.obj \| bin\ obj\`); typed or picked, one form; visible and editable in the query |
| Hiding by picking | `X` on a hit hides its folder **by name**, everywhere: appends `Release/` (the hit's parent's name) after the `\|`. `X` again right after replaces it with the next folder up (`obj/`), like uBlock's picker widening the selection; any other key ends the widening. A hit right in the searched folder hides itself (its name) | Changed while building (2026-12-15): anchored paths (`/proj1/obj/Release/`) would need one pick per project, and build clutter repeats across projects; by name matches how .gitignore lists build output. Too much hidden shows in the chip's count, and a click undoes it |
| Names with spaces | A space in a picked name becomes `?` (a word can't hold a space; `?` matches it) | Simple, and it shows in the query as typed text would |
| Showing what's hidden | One row pinned above the hits: `hidden: build/ (1 234) · bin/ (87)`; click a chip (or `Backspace` on the empty query, as for the facet filters) to bring it back | The issue's "pinned at the top"; counts show the clutter removed |
| Collapse | Not now: hiding covers it with less machinery; a collapsed folder row ("build/ — 1 234 hits") is stage 4 if hiding turns out too blunt | Keep the list flat; the hidden row already gives counts |
| Remembering | Hidden folders stay for this search session only; a config `search_hide = ["bin/", "obj/", "target/"]` (default empty) adds standing ones, shown in the hidden row like the others | Build folders differ per language; the user decides. `.gitignore` support is an open question |

## Stages

- [x] 1. Commander wildcards: whole-name matching, `/` path patterns, `**`; ranking and
      highlighting follow; README and tests.
- [x] 2. Exclusions after ` | ` (names and `folder/`), the hidden row with counts and
      chips to bring a folder back.
- [ ] 3. ~~`X` picks a hit's folder to hide, `X` again widens by one level.~~ Built, then
      taken out (2026-12-15): too confusing. The hit vanishes at once, so the next `X`
      widens a folder of a path you no longer see. If it comes back: a picker line
      showing the whole path with the part to hide marked, ←→ to move it, a live count,
      Enter to hide (see git history for the first version).
- [x] 4a. `search_hide` in the config: names everywhere, places (`~/…`, `/…`) there and
      not when searching inside them; mauve chips first in the hidden row, the total in
      the bottom border; a click shows them for this search.
- [x] 4c. `search_skip` (default `.git`, `node_modules`): never read, said in the hidden
      row ("skipped … (not read)") when one was met. The drive index keeps the fixed list.
- [ ] 4b. Maybe: collapsing instead of hiding.

## Open questions

- Honour `.gitignore` (build output usually is ignored)? Strong effect for code
  projects, none for photo folders; a toggle (`Ctrl+G`?) rather than always. With the
  same pattern syntax, its lines would become hidden-row entries (`!` lines bring
  things back, as in git).
- Should hidden folders also be left out of the walk (faster), or only out of the hits
  (bring back without walking again)? First: only the hits.

## Notes from building stage 1

- Folders are matched as `path/` (`search::subject`), so a trailing `/` in a pattern
  means folders, as in gitignore.
- Ranking uses `find` and steps over the anchoring `/` (`match_start`); the named group
  `m` is only used for highlighting the rows shown. Over 2 million paths: 160 ms for
  `*.txt` (all hit), ~40 ms for narrow patterns; plain text is ~130 ms.

## Notes from building stage 2

- The hidden row uses the empty line between the query and the hits: nothing moves.
- Regex mode doesn't split at `|` (it means "or" there); nothing is hidden in it.
- Counts are among the hits of the query before hiding (a path hidden by two words
  counts for the first).

## Notes from building stage 4a

- Hidden, not skipped: those folders are still walked, so counts are exact and showing
  them again is instant. `.git` and `node_modules` stay skipped (never walked, no
  counts); a configurable skip list only if walking something turns out too slow.
- A leading `/` means a place on disk in the config, but "anchored at the search
  folder" in the query: the config is about places, the query about the search.
- Regex mode hides nothing, the config's entries included.
