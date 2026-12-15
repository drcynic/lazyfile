# Plan: permissions (shown in the list, changed with `:chmod`)

Written 2026-12-16.

## Goal

See at a glance what is unusual about a file's permissions, and change them without
leaving lazyfile, undoably, for the selection across folders.

```
photos/          (empty, read-only)
deploy.sh        (executable)
id_ed25519       (read-only)
lost+found/      (no access)
passwd-helper    (set-uid)
```

## Decisions

- **Annotations, not glyphs.** The same dim words in brackets as `(empty)` and
  `(no files)`, joined by commas. Nothing new to learn, and they read without a legend.
- **Only exceptions.** A file you can read and write gets nothing. Marked: `read-only`
  (you can't write it), `no access` (you can't read the file or enter the folder),
  `executable` (files only), and in peach `set-uid`, `set-gid`, `writable by all`.
- **For you, not by bits.** Read-only means *you* can't write it: the owner, group or
  other bits that apply to the current user (supplementary groups included). As root,
  nothing is read-only.
- **`executable` always**, also in folders full of them (`~/.local/bin`). Predictable
  beats clever; revisit if it's noise.
- **Not on file systems without real permissions** (FAT, exFAT, NTFS through FUSE, phones
  through ifuse): there every file reads `rwxrwxrwx` or `rwxr-xr-x`, so `executable` and
  `writable by all` would be on every row. Read-only and no access still show.
- **`writable by all` not on folders with the sticky bit** (`/tmp`): that's the point of
  those.
- **Windows:** only `read-only` (the attribute). Executables are known by extension, and
  the kind tint shows them already.
- **The preview** shows the whole mode: `Mode  rwxr-xr-x (755)`, with the owner when it
  isn't you (`· root`).
- **`permission_marks = false`** in the config turns the annotations off (on by default).
- **`:chmod`, not a dialog:** `644`, `+x`, `g-w,o-r`, `a+rX`; the command list shows the
  common ones (no completion of modes). No default key; `[bindings]` can give it one.
- **Undo:** every item's old mode is journaled first; undo restores it, and refuses an
  item whose mode changed since.
- **Never through links:** `chmod` on a link changes its target, so links are skipped.
- **Not in scope:** owners (`chown` needs root, lazyfile asks for no passwords), ACLs,
  extended attributes.

## Stages

- [x] 1. Annotations in the list, the mode row in the preview, `permission_marks`.
- [x] 2. `:chmod` (octal and symbolic) on the selection, journaled, undoable.
- [x] 3. `-R` with `X`, a count before it runs; a warning before you lock yourself out
      (your own `x` off a folder, your own `r` off anything); Windows read-only.
      The count comes from the size scanner when it has counted (the UI doesn't walk the
      tree to ask).
- [ ] 4. Docs: a short page, README summary, changelog.

## Open questions

- Is `(executable)` on every row of a bin folder noise in practice?
- Should `no access` folders stay enterable (showing the error), or refuse at once?
