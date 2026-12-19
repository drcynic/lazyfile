# Archives

`→` or `Enter` on a zip, tar or tar.gz goes into it like into a folder; `←` at its top
comes back out. The frame is orange inside.

- The filter, sorting, selection and preview work as in any folder.
- **Copying out:** select items and `C` into a real folder (or the other of two panels).
  Names are checked, the space must fit, and every file must come out at its size and
  checksum, otherwise it stops and removes what it wrote. `U` undoes it.
- `:extract` unpacks each archive beside itself and keeps it.
- `:unzip` does the same, then moves the archive to the trash.
- `:zip` turns each folder into a zip beside it (checked), and the folder goes to the
  trash.

Nothing inside an archive can be changed, and moving out isn't possible: copy instead.
