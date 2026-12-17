# Configuration

`:config` opens the config file in quick edit; when there's none yet it's made first,
with every setting at its default and a comment each (the example below).
`:config_reset` writes that default over it, saved like a quick edit: `u` brings the
old file back. Settings apply at the next start.

lazyfile starts in the folder you start it in (or the one given), not where it was
left; that folder is the first step back (`Alt+←`). Toggles you change win over the
config from then on: `show_hidden` in the config is where a fresh session starts.
Delete `session.json` to start fresh.

## The settings

```toml
# ~/.config/lazyfile/config.toml — every setting is optional; these are the defaults
# (:config opens this file, :config_reset writes it again)
icons = "nerd"            # "nerd", "emoji" or "ascii"
show_hidden = true
keyboard_layout = "us"    # what Shift+1…9 and the key above Tab type: "us", "uk", "de", "ch", "fr", or nine characters
folder_sizes = true
scan_network = false      # also count folders on network and FUSE mounts
preview_max_bytes = 262144
preview_enlarge = 4       # small pictures enlarged to fill the preview, at most this many times (1: never, 0: no limit)
image_protocol = "auto"   # "kitty-direct", "kitty", "sixel", "iterm2", "halfblocks", "none"
size_format = "magnitude" # or "bytes"
search_max_entries = 2000000   # paths the search lists at most
drive_roots = []          # where drives are mounted; empty: /run/media/$USER, /media, /mnt (Windows: the drive letters)
mount_phones = true       # mount iPhones/iPads plugged in (needs ifuse) and list them as drives
start_in = "last"          # started without a folder: "last" (where you left it) or "here" (the shell's folder)
drive_low_free = 0.15     # free space below this share is drawn peach, below a third of it red
index = []                # drives that get an index (names or mount points, * for anything)
search_hide = []          # hidden in every search, counted: "obj/" (everywhere), "~/.claude/" (that place)
search_skip = [".git", "node_modules"]  # folder names the search never reads (no counts)
compare_skip = [".Spotlight-V100", ".Trashes", ".Trash-*", ".fseventsd", ".TemporaryItems", ".DocumentRevisions-V100", "$RECYCLE.BIN", "System Volume Information"]  # folder names :compare leaves out (with search_skip; * for anything), counted as skipped
folder_index = true       # the jump list finds folders by name, from an index of home and the bookmarks
folder_index_skip = ["node_modules", "target", "obj", "build", "dist", "__pycache__", "venv", "AppData", "Library"]  # never walked into (nor hidden folders)
duplicates = true         # say when a previewed file's content is in another folder too (hashes kept in the state folder)
confirm_trash = "folders" # the trash asks first for: "folders" (with a file below; and several items), "multiple", "always"
edit_max_bytes = 1048576  # quick edit opens text files up to this size
wrap = true               # long lines wrap in the preview and quick edit (Alt+Z toggles)
keys = "commander"        # typing filters, commands on Shift; "vim": h j k l, / filters; "vim-direct": d m c r n t without Shift too
editor = "quick"          # → on a file being read: "quick" edit, or "external" (below)
editor_command = ""       # the editor for E (and editor = "external"); empty: $VISUAL, $EDITOR, vi
unbind = []               # built-in keys taken away, e.g. ["d"]
size_underline = true     # bytes: underline the first digit of each group of three
size_bars = true          # a bar beside each size, against the folder's biggest item
git = true                # in a git repository: change marks, ignored dimmed, the branch
permission_marks = true   # after a name: (read-only), (no access), (executable), (set-uid), …
keyboard_guard_ms = 500   # two different weighty commands this fast (ms): the second is held back; 0: off
transitions = true        # folders slide in and out; panels ease into place when the layout changes
transition_ms = 100       # how long going into a folder takes; panels take 1.5 times as long

# Outside programs that preview files (before the built-in previews), e.g. camera RAW:
# [[previewers]]
# name = "RAW"
# match = ["*.cr3", "*.nef", "*.arw"]
# command = ["exiftool", "-b", "-PreviewImage", "{path}"]
# output = "image-stdout"

[bindings]                # keys of your own: action = "key" or ["key", …] (see Key bindings)
```

Previewers are described in [preview](preview.md#previewers-of-your-own), bindings in
[keys](keys.md#your-own-keys).

## Files

| File | |
|---|---|
| `~/.config/lazyfile/config.toml` | Settings (optional) |
| `~/.local/state/lazyfile/undo.json` | The undo stack |
| `~/.local/state/lazyfile/journal.jsonl` | Every file operation, written before it runs |
| `~/.local/state/lazyfile/bookmarks.json` | The bookmarks (made once from `spaces.json` of earlier versions) |
| `~/.local/state/lazyfile/session.json` | The session, written on quit: hidden files shown, the sort, line wrap, the history of visited folders (the last 300; several lazyfiles quitting add theirs to it), the commands run last and the command line's history (merged like the folders), what the compare view lists, two panels (the other list's folder, filter and history, which side is active), the search's hidden list open |
| `~/.local/state/lazyfile/folders.txt` | The folder index: every folder below your home and bookmarks (names and dates, to a depth of 8), for the jump list to find folders by name. Walked in the background when older than six hours, corrected by every folder lazyfile lists; `folder_index = false` turns it off |
| `~/.local/state/lazyfile/collections/` | [The collection](../README.md#collections): `collection.collection`, and any you keep there |
| `~/.local/state/lazyfile/hashes.txt` | The duplicate index: files you previewed, copied or moved, with their size, date and hashes, to say where the same content is too |
| `~/.cache/lazyfile/sizes.json` | Folder sizes |

On macOS and Windows these live in the platform's usual folders.
