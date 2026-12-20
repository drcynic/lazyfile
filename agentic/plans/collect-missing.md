# Collect what is missing on the other side

Use case: thousands of photos on two drives. The target has some of them renamed and
sorted into folders. Bring over only the new ones, and keep them at hand to sort later.

## Decisions

- **Content decides, not names.** Renamed or moved files on the target must count as
  there. Names are useless for that; content is not.
- **Size first, reading last.** Every file on both sides is listed with its size (no
  reading). A size the target lacks is new at once. Same size and same date (two seconds
  apart at most, as FAT keeps no finer) counts as there without reading: renaming and
  copying keep the date (lazyfile's copies set it). Only a same size with another date is
  read: the quick hash (first and last 64 KB), then the full hash, both kept in the
  duplicate index.
- **No new index for this.** Listing tens of thousands of files with their sizes takes
  seconds, also over USB; the hashes that had to be read are kept in the duplicate index
  (`hashes.txt`, size and date with each). A per-drive listing kept between runs is only
  worth it if listing turns out slow.
- **The result is the collection.** It asks first when the collection has something, and
  `U` restores the old list (a journaled rewrite of its file).
- **The collection follows copies made from it.** Copied out of the collection shown,
  its rows become the copies, so the newly arrived files are what is left in it to rename
  and sort. Undo turns them back into the originals.

## Stages

- [x] `HashIndex::missing` and the worker job; `:collect_missing` with two panels.
- [x] The collection follows copies made out of it (and back on undo).
- [ ] A mark on drives whose content is known (in the jump list and the path line), if
      listing big drives turns out slow and a kept listing is added.
- [ ] Maybe: a dry count first ("412 of 3,108 are new") before the question.

## Open questions

- Should edited photos (same name, other content) be flagged instead of counted as new?
