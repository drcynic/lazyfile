# Key schemes and bindings

lazyfile has two key schemes, and step 2 lets anyone bind keys to actions in the config.

## Where it stands

- `keys = "commander"`: typing filters, commands on Shift, Total Commander's F-keys.
  The name says where it comes from: Total and Double Commander's quick filter and
  F-keys.
- `keys = "vim"` (the default since 2026-12-13, for now): `h j k l` move, `gg` `G`, `J`
  `K` extend the selection, `H` `L` history back and forward (ranger), `Alt+h l j` as `Alt+← → ↓`, `/` types into the
  quick filter. Commands are the Shift letters without Shift (`.` hidden files instead
  of `h`, go to a path only `Ctrl+L` instead of `g`); `1`…`9` go to a space. Built as a
  translation layer (`App::vim_key`) in front of the normal key handling, so every key
  of the commander scheme keeps working; the footer and help relabel through
  `ui::vim_label`.

## Decisions

| Topic | Decision | Why |
|-------|----------|-----|
| Schemes | Two, chosen in the config; no switching while running | Each changes what plain letters do; switching mid-session would surprise more than help |
| Two-key commands (ranger's `yy` `dd` `pp` `cw`) | Not in the vim scheme; only `gg` | Every command would wait for a second key; single letters are faster, and users can bind them (step 2) |
| Ctrl+h j k l | Not used for movement | Most terminals send Backspace, Enter (and `Ctrl+L` is go-to) for them; Alt works |
| Bindings | `[bindings]` table: action name → key, or a list of keys | Readable, and the defaults keep working beside them |
| How bindings work | A binding translates the user's key into the action's built-in key before the scheme does | The same layer as the vim scheme: no second dispatch to keep in step |
| Key syntax | `x`, `X`, `ctrl-x`, `alt-x`, `shift-x`, `F1`…`F12`, `enter`, `esc`, `tab`, `space`, `del`, `left` … | What the footer and help already write |
| Conflicts | A key bound twice, or a binding on a key the scheme uses for something else (`j` in vim): a warning at start, in the same place as a broken config; the binding wins | Visible, never silent |
| Shown keys | The footer and help show the user's key for an action, not the built-in one | Otherwise the hints lie |
| Default scheme | `vim` (2026-12-13, "for now") | The author and the first tester kept pressing `j` `k`; Shift commands felt odd |
| Commands | Every action is also a named command (`:trash`, `:sort size`); key-less actions (`snapshot`, `compare`, `verify`, `zip`) are commands only, and can be bound | One list of actions for keys, help and the command line (2026-12-13) |
| Unbinding | Allowed: `unbind = ["d", "D"]` takes built-in keys away (the action keeps its other keys and any binding) | No reason against it; a separate list keeps `[bindings]` purely additive |

## Stages

- [x] 1. The vim scheme's commands without Shift; `H` `L`, `Alt+h l j`; `.` hidden; digits
      to spaces; footer and help relabelled. The scheme `"default"` renamed `"commander"`.
- [x] 2. Actions with names: `keymap::ACTIONS`, action → built-in key (commander) and
      vim key, with a description; the list commands (and `filter`, `space_1`…`9`, done
      directly).
- [x] 3. `[bindings]` and `unbind` in the config: parsing keys, the translation (before the
      vim scheme, which a bound key skips), warnings at start (unknown action or key, a
      key bound twice, a key that had another action), the help lists the bindings.
      The README's action table is checked against `ACTIONS` by a test.
- [ ] 4. The footer and help built from the action table, showing the bound keys (they
      are fixed text now: that is most of the work).
- [ ] 5. Bindings in the modes that have their own keys (spaces picker, search, quick edit,
      rename dialog), if asked for.

## Open questions

- ~~Which scheme is the default?~~ `vim`, for now. Asking at the first start (one
  question, saved to the config) stays an option.
- User-defined actions: a binding that runs a command line, as if typed after `:`
  (see [command-line.md](command-line.md), named commands since 2026-12-13):
  `"alt-s" = ":sort size"` runs a lazyfile command, `"ctrl-g" = ":!git status"` a shell
  command with the output in the preview, `"ctrl-t" = { line = ":!tig", terminal = true }`
  hands the terminal to tig. Action names and command names are the same.
  An extension of stage 3, not needed for it. Safe by default (decided 2026-12-13):
  no command bindings ship with lazyfile; a binding only fills the command line, and
  `Enter` runs it (`Esc` cancels), so you always see what is about to run; running at
  once needs `run = true` on that binding. Commands can't be undone, so the README
  says so next to the feature.
