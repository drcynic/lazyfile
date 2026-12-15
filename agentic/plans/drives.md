# Plan: drives (USB sticks, SD cards, external disks)

Goal: plug in a stick, see it in the sidebar with its free space, and send files there
with one key, without walking to it first. Unplug it safely when done.

Written 2026-12-13 from the user's use case ("copy files to a USB stick").

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Detection | Watch the mount table (`/proc/mounts` on Linux, polled every ~2 s in a worker). A drive is a mount under `/run/media/<user>`, `/media` or `/mnt` (macOS later: `/Volumes`). Config `drive_roots` overrides the list | No tool and no root needed; catches sticks, SD cards and external disks the desktop mounts. Polling is cheap and works everywhere (`/proc/mounts` doesn't support inotify) |
| Sidebar | A **Drives** section below Spaces, set apart with padding: icon, label, **free space** (`12.3G free`), keycap. No total size and no bar (too tight in the sidebar width) | The user: free space is what matters |
| Low space | Free space colored when low: peach below 15 % free, red below 5 % | One glance tells whether things will fit |
| Keys | Drives are temporary spaces: they take free slot numbers while plugged in, are never saved, never replace a space. `Shift+digit` goes there, `Tab` picker as for spaces | All digit keys keep one meaning; nothing new to learn |
| Send | `Ctrl+Shift+digit` (or `Alt+Shift+digit`) **moves** when the target is on the same file system as the item and **copies** when it is on another one. The flying label and the message say which. Explicit choice stays in the picker (`m`/`c` + digit) | What file managers do on drag; taking files off the computer by putting them on a stick is rarely wanted. The user agreed |
| Free space check | Before a copy or cross-device move, sum the sizes (folders: the size scanner's totals, else a quick walk) and refuse with a clear message if they don't fit | Fails before writing, not halfway |
| FAT checks | On `vfat`/`exfat`/`msdos` targets: warn before starting about files over 4 GB (FAT32) and names with `: ? * " < > \|` (and trailing dots/spaces); offer to skip those or cancel | Most sticks are FAT; errors halfway through are confusing |
| Progress | The footer progress as for any copy; the drive's free space updates while copying | Slow sticks make progress matter |
| Eject | `e` in the picker on a drive: wait for running copies to that drive, `sync`, then `udisksctl unmount` + `power-off` (when installed; else `umount` and a note). The drive leaves the sidebar | Safe removal is half of the workflow |

## Stages

- [x] 1. Detection worker and the Drives section: label, free space (statvfs), low-space
      colors; drives appear and disappear while lazyfile runs.
      Built: `src/drives.rs` (`parse` of /proc/mounts, `/dev/` sources below the roots;
      `space` via statvfs; `watch` polls every 2 s and sends `Msg::Drives` on change).
      Config `drive_roots`, `drive_low_free` (0.15; red below a third of it). A click on
      a drive goes there. Network mounts are left out (open question settled).
- [x] 2. Drives as temporary spaces (keycaps, `Shift+digit`, picker); send = move or copy
      by file system, for spaces and drives alike; the flight and message say which.
      Drives count down from 9 (user: a stick filling a gap between spaces irritated).
      Built: `Drive.slot`, `App::number_drives` (each tick and on `Msg::Drives`; remembers
      numbers by mount point for the session), `same_fs` (device ids), copies fly teal
      with `+`. Drive rows join `hits.spaces`, so clicks and flights work as for spaces.
      Moving into a drive never makes it a space. The picker list itself still shows
      only spaces; its digits and m/c reach drives too.
- [x] 3. Free space check and FAT checks before copying.
      Built: in `ops::transfer`, for everything leaving its disk (copies, moves to
      another file system): `walk_items` (no symlinks followed; also gives the progress
      total), `drives::check_fit` (free space, FAT32 4 GB, FAT/exFAT names), `fs_type`
      from the mount table. Applies to any target, not only drives.
      Changed from the plan: it refuses with a message naming the first problem files
      instead of offering to skip them (the user deselects or renames and sends again);
      a skip option can come later if it's missed.
- [x] 4. Eject.
      Built: picker `e` + digit (the Drives heading shows "e eject" while picking).
      `drives::eject_commands` (udisksctl unmount → gio mount -u → umount; then
      `udisksctl power-off` when udisks did it) run in a thread → `Msg::Ejected`. With
      operations pending, `eject_after` defers it to the moment they're all done.
      Leaves the drive first when it's the shown folder.
      Later: the picker's cursor runs on into the drives (`picker_slots`); `e` on a
      drive ejects it; `x`, `p`, Shift+↑↓ leave drives alone.

## Settled questions

- Network mounts: not drives; only `/dev/…` sources count. Except phones (2026-12-15):
  `fuse.ifuse` mounts count wherever they are.
- iPhones/iPads (`src/phones.rs`): KDE and GNOME reach them through KIO/gvfs `afc://`,
  which isn't a file system, so lazyfile mounts them itself with `ifuse` (the same media
  tree Dolphin shows, minus per-app documents) into
  `$XDG_RUNTIME_DIR/lazyfile/phones/<name>`. The drive watcher does it: an Apple USB
  vendor id in `/sys` first, so no command runs without a phone; `idevice_id -l`,
  `idevicename`; a failed mount (not trusted) is told once and retried every 10 s;
  eject unmounts with `fusermount3` and isn't undone until the phone is plugged in
  again; an unplugged phone's mount is taken away. `mount_phones = false` turns it off.
  Mounting automatically rather than on Enter: a phone then behaves like a stick, with
  no "unmounted drive" state in the sidebar.
- A drive keeps its number across plug-ins while lazyfile runs (remembered by mount
  point), when that number is still free.

## Later, if missed

- A skip option for files a FAT stick can't take (now: refuse and name them).
- macOS (`/Volumes`, `diskutil eject`).
