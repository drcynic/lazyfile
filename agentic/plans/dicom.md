# Plan: built-in DICOM previews (optional feature)

Written 2026-12-17. A prototype for discussion, on its own branch: should lazyfile read
DICOM itself, behind a Cargo feature that is off by default?

## Background

`agentic/plans/previewers.md` decided against a built-in DICOM reader: about +1.5 MB
for one narrow file type. Previewers (`dcm2img` from DCMTK, named in the config) cover
it instead, and work. What they can't do:

- picture **and** facts: a previewer gives one or the other, never both;
- the window stored in the file without guessing options (`+Wm`, `+Wi 1`);
- frames of a multi-frame file (paging, stage 7 of the previewers plan);
- anything without DCMTK installed (Windows: an extra download; nothing for the
  JPEG 2000 DICOMs the free DCMTK can't read).

## Decisions (proposed)

| Topic | Decision | Why |
|---|---|---|
| Opt-in | Cargo feature `dicom`, off by default: `cargo install --path . --features dicom` | The default binary stays as it is; those who work with DICOM build it in |
| Library | dicom-rs (`dicom-object`, `dicom-pixeldata` 0.10), pure Rust, no default features: JPEG, RLE, deflate | Shares `image` with lazyfile (one version); no C |
| Order | After the previewers, before the built-in previews: a previewer in the config still wins | Config first, as for every other type |
| Detection | `DICM` after the 128-byte preamble, whatever the name | Series files are often `IM0001`, without an extension |
| Picture | The first frame, 8 bits, windowed by the file's VOI LUT or window, else min-max | What a viewer shows first; matches `dcm2img +Wi 1` exactly on 40 real data sets |
| Facts | Modality, study, series, body part, date, device, slice thickness, pixel spacing, frames | What tells series apart at a glance |
| Patient | Nothing about the patient (name, ID, birth date) | A preview is easily seen by others (a shared screen); a test checks it |
| Strict meta groups | dicom-rs refuses a meta group with a non-numeric UID (some tools write a UUID); then the meta group is skipped, its transfer syntax taken, the data set read as usual | DCMTK reads these files; 2 of 40 real data sets had them |
| Size | Files over 512 MB aren't read (dicom-rs reads the whole file) | A preview mustn't fill the memory |

## Measured (2026-12-17, macOS arm64)

- Binary (`--profile dist`, as the release workflow builds): 8.05 MB → 9.10 MB,
  **+1.04 MB (+12.9 %)**. Without the feature: unchanged.
- 24 more crates, only with the feature (dicom-*, `encoding` with its tables,
  `snafu`, `tracing`, `jpeg-decoder`, …).
- 40 real data sets (CT, CBCT/DVT, XA; GE, Siemens, Philips, NNT, 3D Slicer): all show
  a picture; brightness the same as `dcm2img +Wi 1`. Under 1 ms for a 512 × 512 slice,
  31 ms for a 512-frame volume in one file.

## Stages

- [x] 1. Prototype: feature, detection, first frame, facts, lenient meta group, tests
      (built-in DICOM files written in a temporary folder), CI with the feature.
- [ ] 2. Frames as pages (as PDF pages: ↑↓ while reading, the wheel), needs the
      page logic to look beyond `Kind::Pdf | Kind::Video`.
- [ ] 3. JPEG 2000 DICOMs: dicom-rs uses jpeg2k 0.10 (openjp2 0.6), lazyfile 0.11
      (0.6 freed a null pointer, see `401c145`). Wait for dicom-rs to move up, then
      share the decoder.
- [ ] 4. Release binaries with the feature? (a second asset, or on by default if
      the size is acceptable)

## Open questions

- **Wanted upstream at all?** The first Cargo feature in the project: code built only
  sometimes, CI building both. Alternative: keep it in a fork.
- **Default on?** +1 MB for everyone vs. only for those who build it.
- **Window choice:** the file's first window (as now), or let `←→` while reading
  switch between the windows a file offers (often soft tissue / bone / lung)?
