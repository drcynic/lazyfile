# Plan: the sorting workflow (overview, quick wins, order)

Goal: make lazyfile good at the task it gets used for most: sifting through a noisy
folder (Downloads, an unpacked archive) and sorting each file into the right project
folder. This plan holds the walkthrough that found the gaps, the two small changes, and
the order of the larger plans that came out of it. Each larger concept has a plan of its own.

Written 2026-12-19 from a walkthrough by the user and a tester's feedback.

## The walkthrough: sorting an archive from Downloads

1. **To Downloads:** Esc, Esc, `` ` ``, ↓…, Enter. The folder is noisy, and what matters
   is the newest files, but the age shading doesn't make them stand out.
2. **Find the archive:** typing "zip" into the filter. Quick search matters more than
   hjkl to anyone who uses arrow keys at all.
3. **Unpack:** there are three valid ways:
   - unpack into a folder and trash the zip;
   - browse into the archive and move files out until it is empty;
   - unpack into a collection (new: [collections.md](collections.md)).

   Either way the user has to *find* the unpack commands. Commands are more critical
   than we thought: see [commands.md](commands.md).
4. **Sift:** the unpacked folder becomes a queue to work through. The ideal layout is
   the queue on the left and the destination being picked on the right.
5. **Doubles:** a file that already exists elsewhere is probably sorted already and can
   be trashed. Saying so saves a lot of work: see [duplicates.md](duplicates.md).
6. **Sort in:** find the destination and move. Today that takes Tab, the jump list, drilling
   down, Tab and `M`. It should be `M`, type part of the folder's name, Enter: see
   [navigation.md](navigation.md).

Across all of it, the UI changes state often (panels come and go, widen, swap). Transitions
should make clear where each panel comes from and goes: see [layout.md](layout.md).

## Decisions

| Topic | Decision | Why |
|---|---|---|
| One concept per job | The jump list and the move picker are one panel ([navigation.md](navigation.md)). Help, the command palette and contextual command hints are one panel ([commands.md](commands.md)). Selection, search results, doubles and piped lists can all be collections ([collections.md](collections.md)) | Fewer things to learn; one filter, one ranking and one set of keys each |
| Where panels go | **Left is "where"** (navigation). **The middle is the active list.** **Right is "what and how"** (preview, commands and help, or the other list) | One rule for the layout manager, and it can be learned once |
| Keys keep their meaning | Context changes what is *shown* (sections, hints, suggestions), never what a key does | Keys that change meaning with context bite sooner or later |
| Age shading | Keep the shading normalized between the folder's newest and oldest item (the newest is always brightest), but bend the curve toward the recent end, widen the range, and lower the floor from an hour to a minute | Log age already makes one very old file matter little. What hid recent differences was the narrow range (60 % to 30 %, so a day apart was about 9 %), the even room per order of magnitude, and everything in the last hour looking the same |
| Default key scheme | `commander` becomes the default (`keys` in the config). `vim` stays one setting away | Quick search by plain typing beats hjkl for anyone who sometimes uses arrow keys. The cost (commands on Shift are less discoverable) is what [commands.md](commands.md) pays back, so both should ship close together |
| Transitions | Subtle and fast; ideally nobody notices them, but the app feels calmer than others. Always with a setting to turn them off | See [layout.md](layout.md) |

## Order

- [x] 1. **Quick wins.**
      - Age shading: normalized as before, the curve bent toward recent files.
        Built: `dates::freshness` and `age_range`, shared by the list and the compare
        view. `log_age` counts minutes (floor one minute, was an hour); the newest date
        85 % (was 60 %), the oldest 30 %; brightness falls with x^0.8 of the normalized
        log age. With a newest file of now and an oldest of three years: now 85 %,
        10 minutes 72 %, an hour 65 %, a day 53 %, a week 46 %, a month 42 %, a year 33 %.
      - `keys = "commander"` as the default (config.rs, default_config.toml, the README's
        keys section with commander first, help text, CHANGELOG with a note for users of
        the old default). Tests that relied on vim as the default now set it.
- [x] 2. **Layout manager and transitions:** [layout.md](layout.md). Everything after it
      adds or moves panels.
- [ ] 3. **Command panel** (help, palette, context): [commands.md](commands.md). Fixes the
      tester's complaint and makes the commander default discoverable.
      Stages 1 to 5 built; stage 6 (modes as context) waits for the docked dialogs.
- [x] 4. **Navigation panel, folder index, move picker:** [navigation.md](navigation.md).
- [ ] 5. **Docked dialogs,** rename first: [docked-dialogs.md](docked-dialogs.md).
- [ ] 6. **Duplicates:** [duplicates.md](duplicates.md). Reuses the folder walker from 4.
- [ ] 7. **Collections:** [collections.md](collections.md).

## Open questions

- Is 6 (duplicates) worth doing before 5? It is independent of the layout work and
  might be the more distinctive feature.
- Is the commander default enough on its own, or does first start need a one-line hint
  ("typing filters · : commands")?
