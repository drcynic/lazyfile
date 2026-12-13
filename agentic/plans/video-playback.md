# Idea: play videos in the preview

Parked 2026-12-13 by the user ("keep this for later"). Not started.

## What was discussed

- **mpv (preferred):** `mpv --vo=kitty` with `--vo-kitty-left/top/cols/rows` draws into
  the preview rectangle (Konsole speaks the kitty graphics protocol). lazyfile steers it
  over `--input-ipc-server` (pause, seek, stop) and keeps the terminal input itself.
  Audio and picture stay in sync because mpv does both. mpv is an optional tool:
  without it, `O` opens the external player as now.
- **Alternative:** decode frames with ffmpeg at preview size and send them with the
  existing direct kitty placement; audio through `ffplay -nodisp`. No new tool, but A/V
  sync is fragile and it is more code.
- **Keys (proposal):** `Enter`/`p` plays in the preview, `Space` pauses, `←→` seek,
  `Esc` stops.
- **Limit:** every frame goes through the terminal as image data: at preview size
  (~1000×600 px) roughly 10–25 fps in Konsole. For "what's in this clip?", not for
  watching; large recordings are scaled down at a CPU cost.
