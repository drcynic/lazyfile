# Plan: layout manager and transitions

Goal: one place decides which panels show and where, and every change between those
layouts is a short eased transition. The transition should make clear which panel goes where and where a
new one comes from. Ideally nobody notices the transitions, but lazyfile feels calmer than
other apps.

Written 2026-12-19. Part of [sorting-workflow.md](sorting-workflow.md).

## Why

Today the layout is computed in `ui/mod.rs` from many flags (two panels, `active_left`,
preview shown, jump list open, searching, reading, command output). Animation is
special-cased: `Slide::Open` / `Slide::Across` for two panels, eased by hand. Every
new panel (navigation on the left, commands on the right, docked dialogs) would add
more flags and more special cases. And the Tab transition, put off in
[jump.md](jump.md), needs exactly what is missing: animating a panel from where it is
to where it goes.

## UI states

- **One panel:** normal; with the preview wide (reading); with navigation; with commands
  or help.
- **Two panels:** left or right active, each normal or with navigation (and commands or
  help over the inactive list).

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Panels have identities | `PanelId`: `ListA`, `ListB`, `Navigation`, `Preview`, `Commands`, `SelectionBox`, later docked dialogs. A list keeps its identity when it changes sides | An animation needs to know that "this rect" and "that rect" are the same panel |
| Layout is a function | `layout(state, area) -> Vec<(PanelId, Rect)>`: pure, no animation, testable on its own | The rules stay readable; tests check layouts without timing |
| Animation on top | Each frame: for every panel, ease its current rect toward its target. A panel that appears grows from its **origin edge** (navigation from the left, commands and preview from the right, a cloned list from its twin), and one that goes shrinks back there | Every transition comes for free: Tab, opening two panels, navigation, the preview widening |
| Origin | A panel that adds something (navigation, commands, help) comes from the side. A panel that extends the active one (the preview, a cloned list) grows out of it | Says what the new panel *is*: extra, or more of the same |
| Timing | Layout transitions about 150 to 200 ms, a fast start and an exponential ease-out. Small things (a column fading, a row's highlight) about 80 to 120 ms | Fast enough not to wait for; the slow end is what the eye follows |
| Content at any width | Lists, previews and panels draw sensibly at any width during a transition: columns (size, date, icons) drop by available width and active/inactive state, not by fixed modes | Needed for the animation, and it is the right rule anyway |
| Fades | Columns and frames fade in and out instead of popping, by blending colors. Only on truecolor terminals; elsewhere they switch | Terminal cells can't be partly transparent; colors can be blended |
| Frame colors | Animate too (active ↔ inactive) | Shows the focus moving |
| Idle | Redraw at about 60 fps only while something moves; otherwise only on events, as now | No CPU when nothing happens |
| Off switch | The existing `transitions` (on/off) and `transition_ms` settings; off jumps to the target at once | Slow SSH, screen readers, taste |
| Path header (later) | Going into or out of a folder whose path is too long to show, the shown part of the path in the frame title scrolls, so you see which part stays and which goes | Makes deep paths readable while moving |

## Stages

- [x] 1. `PanelId` and the pure `layout()`: move today's rules (one panel, two panels,
      jump list on the right, preview, search sidebar, selection box) into it, without
      animation. Tests for each state. No visible change.
      Built: `ui/layout.rs`. `PanelId` (`Sidebar`, `ListLeft`, `ListRight`, `Jump`,
      `Preview`, `Selection`); lists are named by side, and the one list of one-panel
      mode is the side it keeps when a second opens (`active_left`). `LayoutInput::of(app,
      main)` reads the facts (two, active side, jump list, searching, reading / command
      output, the selection box's rows, the slide's eased progress); `layout(&input,
      main)` returns the panels that have room, left to right, the selection box last.
      `draw_all` draws from that list. The opening and Tab slides are still an input
      (`slide_progress`, also used by the list's fade) until stage 2 replaces them.
      Checked by rendering 11 states (one and two panels at three widths, both sides,
      the jump list with one and two, a selection) before and after: identical.
- [x] 2. The animator: current rects per panel, eased toward targets; appear and leave
      from the origin edge. Replace `Slide::Open` / `Slide::Across` with it. The Tab
      transition comes from this.
      Built: `layout::Animator` (in `App::anim`). Each frame `frame(target, main,
      transitions)` compares the layout with the last one; a change starts a transition
      from the rects shown at that moment (also halfway through another), eased over
      1.5 × `transition_ms` (150 ms by default, cubic out), edge by edge so neighbours keep sharing an edge.
      Panels are followed by slot: the jump list and the preview share the right column,
      so one replacing the other keeps the frame and changes the content. A new panel
      starts with no width at the right edge of the panel to its left (the window's left
      edge if none); the selection box rises from the list's bottom. A window resize, the
      compare view (`forget`) and `transitions = false` jump. `widening(id)` drives the
      list's size/date fade (was Tab only; now also leaving a file being read). `Slide`,
      `SLIDE` and `App::slide` are gone; tests move time with `Animator::clock`.
      Not yet: a panel that goes vanishes at once and its neighbours take the room (it
      can't always be drawn any more: the jump list's mode or the other list is gone).
      Ctrl+←/→ opening the other list on the active one's side moves the active list to
      the other side, and since lists are followed by side, its content jumps there.
      After: on Tab the list that narrows is drawn from its last frame as the active list
      (`App::across_shot`, `ui::panels::leaving_row`): the right columns keep their place,
      width and shading and fade into each row's ground by the time they no longer fit;
      notes and the cursor mark fade; the ground and names blend into the other list's look.
      (The widening list's size bar popping in: fixed in stage 3.)
- [x] 3. Width-driven content: list columns drop by width and state; check every panel
      at narrow widths.
      Built: in `list_row` a column that just got room fades in over the next `RAMP` (8)
      columns of width, and out the same way: size and date (with the git mark), and the
      size bar on its own. So widening in a transition or a resize brings them in
      gradually; the widening fade (`Animator::widening`) still applies on top. State: the
      other list stays names only (its columns fade out on Tab, stage 2's `leaving_row`).
      Narrow: a name's notes (`(empty)`, …) go before the name gets shorter than 10
      characters; the bottom rule drops what matters least first (sizes being counted,
      hidden shown, the sort, the selection) and keeps the position; the other list's
      `empty` is indented like its rows. Test `every_panel_draws_at_any_size_and_mid_transition`
      draws each state (one and two lists, both sides, the jump list, a selection out of
      sight, reading, searching) at sizes from 1×1 to 200×40, at the start, middle and end
      of the transition into it.
- [x] 4. Fades for columns and frame colors (truecolor only); with `transitions` / `transition_ms`.
      Built: columns came with stage 3. Frames: on Tab the list becoming active blends its
      frame from the quiet `SURFACE1` to its color (lavender, yellow while something is
      selected, peach in an archive) and its bookmark tab from quiet to lit; the leaving
      list the other way (`draw_panel`, while drawn from `across_shot`). Both follow the
      widening progress, so leaving a file being read also brings the frame back up.
      `path_title_of` takes how muted (0…1) instead of a flag. Truecolor: lazyfile draws in
      RGB everywhere already (no 256-color fallback), so blending asks nothing new of the
      terminal; nothing to switch.
      Not yet: the frame muting when the jump list opens or a file is read still switches
      at once (only coming back fades).
- [x] 5. The path header scrolling.
      Built: `Turn` remembers the folder it came from. `path_title_of` is split into
      `path_parts` (head, parts), `first_shown` (the fit rule) and `sliding_path`: while a
      turn runs, when one path is inside the other under the same head and the shown part
      changes, the title is a window over the longer path's characters whose start slides
      from the old title's to the new one's with the turn's eased progress. The folder
      entered or left is never cut (that looked distracting): going in, it pops in once
      the slide has made room; going out, it pops out at once. The bright, bold last
      folder moves with the pop. A cut on a slash shows `…/` once. Not
      when everything fits, across heads, or with a name too long for the room.

## Open questions

- **Exact easing:** exponential out or cubic out? Try both at 150 and 200 ms in a real
  terminal; it depends on how many columns a panel moves.
- **Tests and time:** the animator takes `now` as a parameter (as the slide test does
  with `Instant::now() + 5s`), so tests pick the frame they check.
- **Text during a slide:** truncate or clip? Clipping (text stays where it is while the
  frame moves) probably looks steadier.
