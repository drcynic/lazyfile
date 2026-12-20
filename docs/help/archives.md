# Archives

`→` or `Enter` on a zip, tar or tar.gz goes into it like into a folder; `←` at its top
comes back out. The frame is orange inside.

- The filter, sorting, selection and preview work as in any folder.
- **Copying out:** select items and `C` into a real folder (or the other of two panels).
  Names are checked, the space must fit, and every file must come out at its size and
  checksum, otherwise it stops and removes what it wrote. `U` undoes it.
- `:extract` unpacks each archive beside itself; it asks whether the archive stays
  (`Enter`) or goes to the trash (`t`).
- `:zip_each` turns each folder into its own zip beside it (checked); it asks whether
  the folder stays (`Enter`) or goes to the trash (`t`).
- `:zip` puts the selection into one new zip, named as you say; `Enter` keeps the
  originals, `Ctrl+T` moves them to the trash.

Nothing inside an archive can be changed, and moving out isn't possible: copy instead.
