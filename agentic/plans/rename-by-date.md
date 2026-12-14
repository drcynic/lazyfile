# Plan: renaming by date and place

Written 2026-12-14 from the user's request: cameras and phones name files `IMG_4711.JPG`,
`MOV_0815.MOV`; names with the date (and the place) are what one wants.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Where | In the multi-rename dialog, as new codes beside `$&`, `$n`: `$T` (time) and later `$P` (place) | The dialog already has the preview, colors, problems and undo; no new UI to learn |
| Date format | `$T` alone in the pattern; its format in a **Date** row shown below "Rename to" while `$T` is used: `YYYY YY MM DD hh mm ss`, anything else as typed. Default `YYYY-MM-DD hhmmss` | The user found strftime-like codes inside the pattern too cumbersome; a separate row reads like a form |
| Quick way | `Alt+T` puts `$T` into "Rename to" (replacing the default `$&`) | The common case: one key, Enter |
| When taken | Photos: EXIF `DateTimeOriginal`, else `DateTimeDigitized`, else `DateTime` (camera's local time, kept as is). MP4/MOV/M4V/3GP: the `mvhd` creation time (UTC → local time). Else the file's modification date | Read directly (kamadak-exif is there; MP4 boxes are simple): no ffmpeg needed |
| Fallback shown | Names from the file date are drawn shaded in the preview, with "file date" after them | The user sees which files had no capture date |
| Reading dates | In a worker when `$T` first appears; the preview header shows "reading dates…" until done and Enter says so instead of renaming | Many photos on a slow drive take a while; the dialog stays responsive |
| Same second | Names that would collide (burst shots, or an existing file) get ` (2)`, ` (3)` before the extension, only for patterns with `$T` | A date can't be unique; refusing would make the feature useless for bursts |
| Place (`$P`) | Built-in GeoNames city list (cities > 15 000 without city districts (PPLX: "Mitte" for Berlin), ~31 000 entries, with regions and country names: 406 KB gzipped TSV, `data/places.tsv.gz`, made by `tools/places.py`): nearest city within 30 km, else region and country of the nearest within 300 km. A **Place** row with the words `city`, `region`, `country` as a template, like the Date row; missing or repeated parts drop out with their separator | Measured 2026-12-14; under the user's 1 MB budget. Offline: no photo positions sent anywhere. CC BY 4.0: credit in the README |
| Place source | Photos: EXIF GPS; videos: the `©xyz` box (ISO 6709, e.g. `+52.5200+013.4050/`) | iPhones and most cameras write these |

## Stages

- [x] 1. `$T` with the Date row: `src/taken.rs` (EXIF, MP4 `mvhd`, file date), the
      worker, the Date row, `Alt+T`, shading for file dates, ` (2)` on collisions,
      README and tests.
- [x] 2. `$P` with the Place row: the city data (build script or a checked-in compact
      file), nearest-city lookup, GPS from EXIF and `©xyz`.
- [ ] 3. Maybe: `$T` in the single rename (one file) too; time zones for videos from
      `com.apple.quicktime.creationdate`.

## Open questions

- Should the date format be remembered between runs (state file), so a chosen format
  sticks?
- `$P` for files without GPS: empty, or the text "unknown"? (Empty, with the double
  space around it tidied.)

## Notes from building stage 2

- Lookup is a linear scan over the cities: 0.3 ms each, 10 ms to load the list (only
  when `$P` is used). Fast enough; no spatial index needed.
- Videos: only `udta/©xyz` is read. Apple also writes
  `com.apple.quicktime.location.ISO6709` in `moov/meta`; add it if iPhone videos turn
  up without a place.
