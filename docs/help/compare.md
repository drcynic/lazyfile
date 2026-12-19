# Comparing and syncing

`:compare` (with two panels) compares the two folders all the way down. The view shows
each file's state between the halves:

- `▶` only on the left, `◀` only on the right;
- `≠▶` different and newer on the left, `◀≠` newer on the right, `≠` neither newer;
- `=` the same.

By content (the start) the bytes decide; `b` switches to size and date (quick, for slow
drives). Files moved or renamed on one side are matched by content.

- `→` shows what differs inside the focused pair: lines for text, bytes otherwise.
- `Space` and `a` choose pairs, `<` `>` set the direction, `c` syncs what is chosen.
- `f` filters what is listed, `F5` compares again, `Ctrl+X` swaps the sides.

Syncing is journaled like every operation: `U` undoes it.
