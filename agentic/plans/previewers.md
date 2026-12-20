# Plan: previewers (outside programs as previews)

Written 2026-12-15. The question was DICOM previews: a pure-Rust DICOM reader costs
about +1.5 MB (measured, release build: 12.9 MB → 14.4 MB), too much for one narrow
file type. JPEG 2000 alone was built in instead (+0.37 MB), being a general image
format. For the rest, lazyfile should be able to use what the user has installed.

**Update 2026-12-20:** DICOM is built in after all (`src/dicom.rs`, dicom-rs). A previewer
starts a program for every file; going through a series with `j` held, that was the slow
part (see PR #40), and the contributor who uses it asked for it. The +1.5 MB is accepted.
Previewers stay for everything else; one configured for DICOM still comes first.

## Goal

Any file type gets a preview when some program can turn it into a picture or text,
named in the config, with nothing in the binary for it. Examples:

| Files | Program | Gives |
|---|---|---|
| Camera RAW (`*.cr3`, `*.nef`, `*.arw`, …) | `exiftool -b -PreviewImage` | picture (the embedded JPEG) |
| 3D models (`*.stl`, `*.obj`, `*.glb`) | `f3d --output` | picture |
| Audio | `ffmpeg … showwavespic` | picture (a waveform) |
| Anything | `file`, `mediainfo`, `exiftool` | text |

## Decisions

- **Config, not code.** `[[previewers]]` entries in config.toml; nothing configured,
  nothing changes. Follows "general code, specific config" (CLAUDE.md rule 6).
- **No shell.** `command` is a list of arguments, file names are single arguments:
  a name with `;` or `$(…)` stays a name. (The security review found exactly this
  kind of hole with `cmd.exe` on Windows.)
- **Time limit.** The same 10 s as the built-in tools (`preview::limited`): a program
  that hangs on a file doesn't hold up every preview after it.
- **Output to lazyfile's private folder** (`private::dir("previewers")`), never a
  shared /tmp; `{out}` is a fresh name there.
- **Not a plugin system.** WebAssembly or loadable libraries would mean an API to keep
  stable, a runtime in the binary and a much bigger surface. Previewers cover the
  common need (show this file somehow); reconsider only if they turn out not to be
  enough (interactive previews, previews of things that aren't files).

## The config

```toml
[[previewers]]
name = "DICOM"                          # shown in the facts ("via DICOM")
match = ["*.dcm", "magic:DICM@128"]     # file names (globs), or bytes at an offset
command = ["dcmj2pnm", "--write-png", "+Wi", "1", "{path}", "{out}.png"]
output = "image"                        # "image" (a file at {out}…) or "text" (stdout)

[[previewers]]
name = "RAW"
match = ["*.cr3", "*.nef", "*.arw", "*.dng"]
command = ["exiftool", "-b", "-PreviewImage", "{path}"]
output = "image-stdout"                 # the picture's bytes on stdout
```

Placeholders: `{path}` (the file), `{out}` (where to write, without an extension; the
program may add one), `{width}` `{height}` (the preview's size in pixels, when known),
`{page}` (for paging, like PDFs).

## Stages

- [x] 1. Config: `previewers` read and checked (unknown placeholders, empty command,
      unknown output: a warning at start, as for other config errors).
- [x] 2. Matching: globs on the name; `magic:` bytes at an offset (hex or text).
      Previewers are tried before the built-in previews? See open questions.
- [x] 3. Running: no shell, the time limit, `{out}` in the private folder; output
      read as an image (the formats lazyfile decodes) or as text (escape codes
      removed, as for the command line's output: `command::clean`).
- [x] 4. Caching: by path, size and date (like the preview cache), so moving back
      and forth doesn't run the program again; old outputs pruned.
- [x] 5. Facts: "via <name>", the program's error line when it fails; a missing
      program says so once instead of failing on every file.
- [x] 6. README section with the examples above, CHANGELOG.
- [ ] 7. (Maybe) paging: `{page}`, a program saying how many pages there are.

## Open questions

- ~~Before or after the built-in previews?~~ **Before** (decided 2026-12-15): a
  matching previewer wins; one that fails or is missing leaves the file to the
  built-in preview, with a fact saying why.
- **Text with colours?** Programs like `bat` or `glow` print ANSI colours. Reading
  them into styled text is more work than stripping them; start with stripping.
- **Examples shipped?** A commented-out set in `default_config.toml` (`:config`
  shows them), or only in the README. Leaning: README, plus one commented example in
  the default file.
- **Windows:** programs found on PATH work the same; `.bat`/`.cmd` previewers are
  refused by Rust's process API for unsafe arguments, which is fine.
