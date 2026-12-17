# Preview

The right side shows the focused item. Moving through a folder of pictures doesn't
flash: the neighbours are prepared ahead.

## What it shows

| Kind | Shown as | Needs |
|---|---|---|
| Text and code | syntax highlighted, the first 5000 lines | |
| Markdown, HTML | a page: headings, lists, links, tables, code | |
| Documents | Word, OpenDocument, PowerPoint, Excel, EPUB, RTF read like a page | |
| Images | the terminal's own graphics, turned upright, with EXIF facts and where they were taken | |
| HEIC/HEIF | as images | `heif-dec` or ImageMagick |
| JPEG 2000 | as images | |
| PDF | a page; the wheel turns pages | `pdftoppm` (`pdfinfo` for the title) |
| Video | a frame and a seek bar; the wheel scrubs | `ffmpeg` (`ffprobe` for the facts) |
| DICOM | the picture in the file's own window, modality, body part, study, series, bit depth, compression; several frames turn like pages (patient names and IDs are never shown) | |
| Archives | contents, sizes, how much is packed; `→` goes into one ([Archives](../README.md#archives)) | |
| Folders | total size, file count, extensions and a size histogram (click one to search for those files) | |
| Binary | a hex dump of the first 1 KB, 16 bytes a row where the pane is wide enough (else 8) | |

Images use kitty graphics, sixel or iTerm2, Konsole's directly, otherwise half blocks.
`image_protocol` in the config overrides the detection. Small pictures are enlarged to
fill the preview, smoothly and at most 4× (a 512 px scan on a big screen; an icon stays
small). `preview_enlarge` sets how far: `8` for small scans, `0` as far as the preview goes,
`1` keeps them at their own size.

Facts above the preview include the size, the date, the [mode](../README.md#permissions)
and, for media, camera, exposure, duration and resolution.

DICOM files (`.dcm`, or any file with `DICM` at byte 128, as scanners write them without
an extension) need no outside program: JPEG, JPEG lossless, JPEG 2000, RLE and deflate
are built in (not JPEG-LS), so going through a series is as quick as through photos.

## Copies of the focused file

- **Where it is too:** every row that holds its content gets a teal dot after its icon,
  in both lists: its copies, and the folders they are in. A list that scrolls also shows
  them as teal dots left of its frame, at their place in the whole list, so a copy out
  of sight can be found (the selection the same way, in yellow). With two panels the files of
  both folders are made known to the duplicate index (in the background), so a copy on
  the other side shows even if you never looked at it.
- **Also in:** when its content is in another folder too, a section at the bottom of the
  preview lists each copy's folder and name (five at most, then how many more). Copies on
  an external drive are left out unless the file is on that drive too; its row in the
  list gets a `≡` while it is focused (only then: after a backup every file has one). `:collect_copies` makes the file and its copies the collection, to
  sort out which to keep.
- lazyfile knows the files you previewed, copied or moved: their sizes and hashes (xxh3)
  are kept in the state folder (`hashes.txt`), checked in the background (size first,
  then the first and last 64 KB, then everything), never over a network. Hard links and
  links are never copies. `duplicates = false` turns it off.
- `:find_duplicates` checks every file in the focused folder (or this one) in the
  background and shows the groups of copies as command output: each group's size, how
  many, and where they are.

## Reading a file

`→` (vim: `l`) on a file widens the preview: the list keeps only the names.

| Key | |
|---|---|
| `↑` `↓` `PgUp` `PgDn` `Home` `End` | scroll (PDF: pages; video: positions; image: `↑` `↓` the previous / next file) |
| `ctrl-d` `ctrl-u` | half a page (vim) |
| `Alt+Z` (vim: `w`) | wrap long lines or not |
| `Shift+↑` `Shift+↓` | the previous / next file, still reading |
| `/` | find in the text as you type, from the top line shown; `↓` `↑` next / previous, `Enter` done, then `n` `N` (`F3` `Shift+F3`) step, `Esc` closes; each match is a tick in the scrollbar |
| `→` | edit it (quick edit) |
| `Ctrl+G` `Ctrl+C` `P` `O` `E` | drag it, onto the clipboard, its path, its app, the editor: still reading |
| `←` `Esc` | back to the list |

Any other key leaves reading and does what it does in the list.

## Quick edit

`→` while reading edits small text files in place (up to 1 MB, UTF-8). `E` opens your
own editor instead; `editor = "external"` makes `→` do that too.

| Key | |
|---|---|
| `Ctrl+S` | save, keep editing |
| `Esc` | done; with unsaved changes: `y` save, `n` discard |
| `Ctrl+Z` `Ctrl+Y` | undo, redo |
| `Ctrl+C` `Ctrl+X` `Ctrl+V` | copy, cut, paste (nothing selected: the line) |
| `Shift+↑↓`, `Alt+Shift+←→`, `Ctrl+L`, `Ctrl+A` | select: lines, characters, the line, everything |
| `Ctrl+←` `Ctrl+→`, `Ctrl+Home` `Ctrl+End` | by word, to start or end |
| `Alt+↑` `Alt+↓` | move the line or selection |
| `Tab` `Shift+Tab` | indent, outdent |
| `Ctrl+F`, `F3` | find as you type, next |
| mouse | click, drag to select, double-click a word, wheel |

A bar beside the line numbers marks changed (peach), added (green) and removed (red)
lines.

Saving is safe: it refuses if the file changed on disk since, keeps line endings and a
BOM as they were, writes a new file and renames it over, and keeps the old content so
`u` undoes the save.

## Previewers of your own

Programs named in the config preview what lazyfile doesn't know. They run before the
built-in previews (the built-in DICOM one too); if one fails or isn't installed, the
built-in preview shows, with a line saying why.

```toml
[[previewers]]
name = "RAW"                            # shown in the facts: "via RAW"
match = ["*.cr3", "*.nef", "*.arw"]     # names, or bytes at an offset
command = ["exiftool", "-b", "-PreviewImage", "{path}"]
output = "image-stdout"                 # picture bytes on stdout

[[previewers]]
name = "3D"
match = ["*.stl", "*.obj", "*.glb"]
command = ["f3d", "--output", "{out}.png", "{path}"]
output = "image"                        # a picture written at {out}

[[previewers]]
name = "media info"
match = ["*.mkv"]
command = ["mediainfo", "{path}"]
output = "text"                         # text on stdout
```

- Placeholders: `{path}`, `{out}`, `{width}` `{height}` (pixels), `{page}`.
- Bytes: `magic:TEXT@OFFSET` or `magic:hex:89504e47@0`.
- No shell runs the command, so a file name is always one argument. A program gets 10
  seconds; its output is kept, so going back doesn't run it again.
- Mistakes in an entry are reported at start.
