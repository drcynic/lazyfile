# Snapshots

A snapshot records what a folder holds: every file's name, size, date and a checksum,
not the contents. One file to keep or send, that opens and compares like a folder.

- `:snapshot` writes one of the focused folder into the shown folder; with a selection,
  one of the selected items (also from another folder: select, go somewhere writable,
  `:snapshot`).
- From a shell: `lazyfile snapshot <folder>` (for instructions to someone else).
- `→` on a snapshot goes into it, read-only, as into an archive.
- With two panels, one live folder and one snapshot, `:compare` shows what is missing,
  extra or different, also files changed with the same size and date.

The format is ncdu's JSON export, so `ncdu -f` and `gdu -f` read it too.
