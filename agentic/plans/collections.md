# Plan: collections (virtual folders)

Goal: a list of real paths that you browse like a folder. Actions on its items act on
the real files. One concept for several things that come up often: keeping a filter
set, the selection, search results, duplicates, a piped list, and unpacking into
something to sift through (Total Commander's "feed to listbox").

Written 2026-12-19. Part of [sorting-workflow.md](sorting-workflow.md).

## Why

- In the walkthrough, one way to deal with an archive was to unpack it into a collection
  and sort from there.
- The same shape keeps returning:
  - "selection as a folder" in [jump.md](jump.md);
  - the piped list in [command-line.md](command-line.md) stage 0;
  - search results;
  - the duplicates list ([duplicates.md](duplicates.md)).

  One concept instead of five.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| What it is | A named list of paths (files and folders, from anywhere), shown as a list like a folder's: same columns, filter, preview, keys | Nothing new to learn for browsing |
| Actions | Act on the real files: move, copy, trash, rename, journaled as always. Moving an item out of the collection's folder updates the path in the collection | The collection is a view, the files are real |
| Removing | "Remove from collection" is its own command and never touches the file; trash is trash | Two different things must never share a key |
| Sources | The selection ("collect"), search results, a filter set over a folder, a piped list, duplicate groups, an archive's unpacked files | Each turns into the same thing |
| Where it shows | Like a folder, with a title that says it's a collection; reached from the navigation panel ([navigation.md](navigation.md)) as a section of its own | Found where places are found |
| Paths that vanish | Shown dimmed ("gone") until removed; never an error | Files change behind lazyfile's back |
| Like an archive | Browsing in and out works as for archives (`archive.rs`): a virtual location | The pattern already exists |

## Stages

- [ ] 1. The model and a virtual location: a list of paths shown as a folder; actions on the
      real files; vanished paths.
- [ ] 2. Sources: the selection and search results become collections.
- [ ] 3. Piped lists ([command-line.md](command-line.md) stage 0) as collections.
- [ ] 4. In the navigation panel; named and kept (if persisted, see below).
- [ ] 5. Unpacking into a collection; duplicate groups as collections.

## Open questions

- **Persistence:** are collections kept between runs (named, in the state folder), or
  temporary unless saved? Probably temporary by default, with a "keep" command.
- **"Unpack into a collection":** unpack into a temporary folder and collect its files,
  or browse the archive's contents as a collection without unpacking? The second is closer to
  browsing into an archive, which exists already.
- **A filter set:** is it a collection (a fixed list), or a saved query (re-run each time)?
  They behave differently when files are added.
- **Order:** is it kept as the paths came in (search ranking, piped order), with sorting
  only on request?
