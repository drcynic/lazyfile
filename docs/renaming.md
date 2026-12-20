# Renaming

`r` (commander: `R`) renames the focused item in place. With several items selected it
opens the rename dialog in the list's place (the preview makes room; on a narrow screen
it covers everything): the fields on the left, every old and new name on the right,
updated as you type.

![Renaming 127 photos by when and where they were taken](screenshots/rename-by-date.png)

## Fields

| Field | |
|---|---|
| Match | the text to replace; empty means the whole name. With regex on, `$1`, `$2` are its groups |
| Rename to | the new name, with the placeholders below |
| Date | how `$T` is written (shown while `$T` is used) |
| Place | how `$P` is written (shown while `$P` is used) |
| Start numbers at | where `$n` starts |

| Placeholder | |
|---|---|
| `$&` | the current name |
| `$n` `$N` | a number counting up, down; `$nnn` pads to three digits |
| `$T` | when the photo or video was taken |
| `$P` | where it was taken |

| Switch | Key | |
|---|---|---|
| regex | `Alt+R` | Match is a regular expression |
| keep extension | `Alt+E` | everything applies to the name without its extension (on by default) |
| plain letters | `Alt+A` | `Kraków` → `Krakow`, `Straße` → `Strasse` |
| ignore case | `Alt+I` | Match ignores upper and lower case: `dsc` finds `DSC` and `dsc` (on by default) |

Colours show where each part of a new name comes from. Clashes and duplicates show in
red and block the rename.

Every name has a checkbox, checked by default. To leave one out, `Tab` past the last
field into the names, move with `↑↓` (`PgUp` `PgDn` `Home` `End`) and press `Space`, or
click the row. A name left out keeps its name and takes no number: `$n` counts only the
names that are renamed. `↑` on the first row goes back to the fields.

## By date and place

`Alt+T` puts `$T` into Rename to: `IMG_4711.JPG` becomes `2026-08-27 140355.JPG`.
`Alt+P` adds `$P`: `2026-08-27 140355 Berlin.JPG`.

- **Date:** from the photo's EXIF data, or the creation time inside MP4, MOV and 3GP
  videos. Without it, the file's modification date, marked "file date". Formats:
  `YYYY-MM-DD hhmmss` (the default), `YYYY-MM`, `YYMMDD_hhmmss`, …
- **Place:** from the GPS position, looked up offline in a built-in list of cities.
  Nothing is sent anywhere. Formats: `city` (the default), `city, country`,
  `city, code`, `code-region-city`. Without a position: no place, and the space or dash
  around `$P` goes too.
- Equal dates (burst shots) get ` (2)`, ` (3)` instead of blocking.

## Earlier renames and presets

`Ctrl+↑` (or `Shift+↑`), in any field, brings back earlier renames (`Ctrl+↓` steps back;
plain `↑↓` go from field to field), all fields and switches; the last 20 are
kept. After them come presets:

| Preset | Makes |
|---|---|
| `$T` | `2026-08-27 140355.JPG` |
| `$T $P ($1)`, regex `.*?(\d+)` | `2015-08-14 Kraków, PL (0381).JPG` |
| `$T $3 $P ($2)`, regex `(DSC\|IMG_)_*(\d+)_*(.*)$` | `IMG_0381_beach.JPG` → `2015-08-14 beach Kraków, PL (0381).JPG` |
| `$nnn $&` | `001 photo.jpg` |
| space → `_` | `my_photo.jpg` |

`↓` goes back towards what you typed. The dialog always opens with the names as they
are, so nothing from last time applies by surprise.

## In your editor

`Ctrl+E` in the dialog opens all the names in `$EDITOR`, one per line. Change the lines, save, quit:
each item gets its line. Lines can't be added or removed.

Every rename, however many items, is one undo step.
