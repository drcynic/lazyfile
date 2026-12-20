# Renaming

`R` (`F2`) renames the focused item. With several selected, it opens the rename dialog:
the fields on the left, every old and new name on the right.

- **Match:** the text to replace (empty: the whole name); `Alt+R` makes it a regex,
  with `$1`, `$2` for its groups.
- **Rename to:** `$&` the current name, `$n` a number counting up (`$nnn`: three
  digits), `$N` counting down, `$T` when a photo or video was taken, `$P` where.
- `Alt+T` puts `$T` in: `IMG_4711.JPG` → `2026-08-27 140355.JPG`. `Alt+P` adds the
  place, looked up offline.
- `Alt+E` keeps the extension (on by default); `Alt+I` ignores case in Match (on by
  default); `Alt+A` writes letters plain.
- `↑↓` go from field to field; `Ctrl+↑` (in any field) brings back earlier renames and a
  few presets.
- `Ctrl+E` opens all names in `$EDITOR`, one per line.
- **Leaving one out:** `Tab` into the names, `Space` (or a click) unchecks a row; it
  keeps its name and takes no number.

Clashes show in red and block the rename. The whole rename is one undo step.
