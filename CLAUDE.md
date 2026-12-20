# lazyfile: notes for Claude

lazyfile is a keyboard-driven, single-panel file manager for the terminal
(Rust, ratatui), the sibling of [lazyissue](https://github.com/pixtur/lazyissue): same
look, layout and patterns. The README and the pages in `docs/` are the user manual. Read
them before changing behavior. The design and stages are in `agentic/plans/lazyfile.md`.

**This repository is public.** Everything committed here is readable by anyone.

## Rules

1. **Commits: allowed without asking, in meaningful blocks** (one commit per coherent
   change). Check `git status`/`git log` first: the user also commits between turns.
   **Never push, tag or create a release** unless the user asks in the current
   conversation. Pushing a `v*` tag will trigger the release workflow.
   Commit messages carry no attribution or co-author lines.
2. **No private data in the repo.** No real paths, file names, user names or host names
   from the user's machine in code, docs, tests, fixtures, screenshots or commits. Use
   placeholders (`~/Pictures`, `project/`, `photo-001.jpg`).
3. **File operations are dangerous.** lazyfile changes the user's real files. See
   [File safety](#file-safety).
4. **Tests never touch real user files.** They work in a fresh temporary directory
   (`tempfile`) and never outside it. No network.
5. User-visible changes get an entry under `## [Unreleased]` in `CHANGELOG.md` and,
   where relevant, an update to `README.md` or the page in `docs/`. The version number
   lives only in `Cargo.toml`.
6. **General code, specific config.** No hard-coded paths, tools or file types beyond
   sensible defaults; every setting has a default so lazyfile works without a config.
   External tools (ffmpeg, pdftoppm, …) are optional: missing ones only reduce features.

## Build and test

```sh
cargo build --profile fast
cargo test --profile fast
```

`fast` is the release profile with incremental builds and without LTO: a one-file change
rebuilds in about 10 s instead of a minute. The binary lands in `target/fast/`. Use
`--release` only to check the release build itself; published binaries use `--profile dist`.

Before calling a change finished, it must build without warnings and all tests must pass.

## Concepts

- **Two key schemes.** `commander` (the default): plain keys go into the quick filter,
  commands are Shift+letter. `vim`: h j k l move, `/` filters, commands are plain letters,
  except what changes files (`D` `M` `C` `R` `N` `T` keep Shift); `vim-direct` puts those
  on plain letters too. The vim schemes translate keys into the commander ones
  (`App::vim_key`).
- **Selection first.** Actions apply to the selection (which may span folders),
  otherwise to the focused item.
- **Optimistic UI.** The list updates at once; slow work (copy, scans, previews) runs in
  workers. The UI never waits on the disk.
- **Everything undoable.** Every file operation is journaled before it runs.
- **Explain, don't outsmart.** The UI never changes a view, filter or mode on the user's
  behalf to hide an awkward result. When a view is empty or hides something, it says why
  and which key shows the rest (`No changed files. f switches the view: 2 new · 15 moved`),
  and the user decides. Less convenient, but predictable, and it teaches the UI.

## File safety

- Every operation is written to the journal (old and new state) **before** it runs.
- Delete goes to the system trash. Permanent delete only after a confirmation.
- Overwrite moves the old file to the trash first.
- Undo checks that the target is unchanged (size + mtime) and refuses otherwise.
- Cross-filesystem moves: copy, verify, then trash the source.
- Never follow symlinks during recursive operations; never delete through a symlink.
- Batches stop at the first error and show it.

## Plans

Larger features have a plan in `agentic/plans/`: decisions with reasons, stages with
checkboxes, open questions. Read the plan before working on its feature. Update it as
stages are finished or decisions change. Small changes need no plan.
