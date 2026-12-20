# Search

Finds files and folders anywhere below the shown folder, as you type.

`Ctrl+F` starts it (commander scheme: `/`). The list fills in the background; you can
type at once.

## What you type

| Mode | Key | Matches |
|---|---|---|
| Text (default) | | every word appears in the path; hits in the name come first |
| Fuzzy | `Ctrl+F` | the letters in order, gaps allowed |
| Regex | `Ctrl+R` | a regular expression (`project.*\.cs$`), any case |

Words with `*` or `?` are patterns, written as in `.gitignore`:

| Pattern | Finds |
|---|---|
| `*.obj` | names ending in `.obj`, at any depth |
| `project*.cs` | names starting with `project`, ending in `.cs` |
| `assets/**/*.obj` | `.obj` files anywhere below an `assets` folder |
| `/*.obj` | only directly in the searched folder |
| `build/` | folders only |

Patterns and plain words mix: `*.obj tree`.

## Hiding

Words after `|` hide what they match: `*.obj | build/ bin/` lists `.obj` files, but
none inside `build` or `bin`. A plain word there is a name: `| bin` hides anything
named `bin`.

The bottom border counts what's hidden (`· 1234 hidden ▴`). Click it for a list with
one row per word; click a row to show those hits again.

## Inside files

`Tab` switches to the second field, **containing**: text to look for inside the files
the name query matches. Each hit shows its first matching line, and the preview starts
there, the text marked wherever it shows; a tick in the preview's scrollbar marks each
line with it in the whole file. Reading the hit (`→`), `/` finds in it. Binary files
and files over 32 MB are skipped.

## Narrowing down

While searching, the sidebar sums up the hits: count, total size, file extensions, and
a size histogram. Click an extension or a size row to filter the list to it; click
again to drop the filter.

## Keys

| Key | |
|---|---|
| `↑` `↓` | move between hits |
| `Space` | select (hits from many folders, then move them at once; copying or moving asks whether to keep their folders) |
| `Enter` | open the file with its app, or enter the folder |
| `Esc` | close the search at the hit's folder, the hit focused |
| `Backspace` (nothing typed) | drop a filter, then leave the search |
| `A` | select all hits |
| `S` | order: best match, name, date, size, extension |
| `H` | show or hide hidden files |
| `R` | rename the hit or the selection, then come back |
| `Ctrl+G` | drag the selected hits (or the focused one) into other apps; the search stays |
| `Ctrl+C` | the selected hits (or the focused one) on the clipboard, to paste into any app |
| `P` | their paths as text on the clipboard |

The query ignores case, so capitals stay commands. Other commands (`D`, `M`, …) go to
the hit first, then act on it.

## Settings

```toml
# always hidden, but counted and shown again with a click
search_hide = ["obj/", "~/.cache/"]

# never read at all (replaces the default)
search_skip = [".git", "node_modules", "target/"]

# stop listing after this many entries
search_max_entries = 2000000
```

- A name (`obj/`) applies everywhere. A place (`~/…`, `/…`, `C:\…`) applies only
  there, and not when you search inside it.
- Hidden folders are still read: that's how they're counted. Use `search_skip` for
  folders too big to be worth reading.
- On a drive with an [index](../README.md#folder-sizes), the list appears at once and
  is corrected as the drive is read.
