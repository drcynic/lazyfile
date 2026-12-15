# Plan: tints (colour by path, from the config)

Written 2026-12-15. To be built after v0.1.0.

## Goal

Paths matching patterns from the config get their names tinted: temporary files in
`/tmp`, build output (`target/`, `node_modules/`, `*.o`), or everything at home slightly
bluish. Nothing is configured by default, so nothing changes until a user adds tints.

```toml
[[tints]]
match = ["/tmp/", "~/.cache/"]      # gitignore-style, like the search's patterns
tint = "peach"                      # one of the theme's shades
amount = 0.3                        # how much is mixed in (default 0.25)

[[tints]]
match = ["target/", "node_modules/", "*.o", "*.pyc"]
tint = "overlay"                    # gray: build output recedes

[[tints]]
match = ["~/"]
tint = "blue"
amount = 0.12
```

## Decisions

- **Patterns:** gitignore style, the same the search understands (`search::glob_regex`):
  `name/` folders anywhere, `*.ext` files, a leading `/` or `~/` anchors the pattern to a
  place. A matching folder tints everything below it, as in gitignore.
- **Mixed, not replacing:** a tint is blended into the colour the row would have anyway
  (kind colour, hidden 55 %, selection yellow, cursor). Several matching tints mix one
  after another, in config order. A JPEG in `/tmp` stays recognisably a JPEG.
- **Git's "ignored" dimming mixes with tints** (decided 2026-12-15): an ignored file in a
  tinted area is both dimmed and tinted.
- **Names and icons only, no row background** (decided 2026-12-15): the background
  stays for the cursor, the selection and the flashes of new files.
- **Named shades** from the theme (blue, mauve, peach, green, teal, red, yellow,
  overlay), not hex values: they fit the theme.
- **Cheap:** patterns compiled once at start (one `RegexSet` per tint); only drawn rows
  are matched.
- **General code, specific config** (CLAUDE.md rule 6): no tints built in, a commented
  example in `default_config.toml`.

## Stages

- [ ] 1. Config: `[[tints]]` read and checked (unknown shade, amount outside 0–1, a
      pattern that doesn't compile: a warning at start).
- [ ] 2. Matching: absolute paths against the patterns (`~` expanded), a folder's
      match covering what's below it; inside archives and snapshots the virtual path.
- [ ] 3. Drawing: the main list, the narrow list, search hits, the compare view, the
      preview's item lists; mixed after the existing shading (hidden, ignored, filter).
- [ ] 4. Tests: matching (anchored, anywhere, below a folder), mixing order, a render
      test with a tinted row.
- [ ] 5. README section, CHANGELOG, the commented example in the default config.

## Open questions

- Does a low amount (0.12) on the text alone read at all, for whole areas like "home is
  bluish"? Try it before settling on the default amount.
- Should the title or breadcrumb show the tint of the current folder?
