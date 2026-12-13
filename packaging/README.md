# Packaging

Recipes for package managers. Nothing here is published automatically.

| Path | What |
|---|---|
| `aur/lazyfile/` | Arch, built from the release's source tarball |
| `aur/lazyfile-bin/` | Arch, the release binary (x86_64) |
| `aur/lazyfile-git/` | Arch, the latest commit on `main` |
| `../flake.nix` | Nix: `nix run github:pixtur/lazyfile`, `nix profile install github:pixtur/lazyfile` |

## Building locally

```sh
cd packaging/aur/lazyfile-git && makepkg -si   # Arch, latest commit
nix build                                       # Nix, from the repository root
```

## After a release (tag `vX.Y.Z` pushed, binaries attached)

For `lazyfile` and `lazyfile-bin`:

1. Set `pkgver=X.Y.Z` and `pkgrel=1` in the PKGBUILD.
2. `updpkgsums` (fills in the checksums from the release files), then
   `makepkg --printsrcinfo > .SRCINFO`.
3. `makepkg` once to check it builds.
4. Copy `PKGBUILD` and `.SRCINFO` into the package's AUR repository
   (`ssh://aur@aur.archlinux.org/<name>.git`), commit, push.

`lazyfile-git` needs no change per release (its version comes from git); push it to the
AUR once.

The Nix flake needs nothing per release: it reads the version from `Cargo.toml` and the
dependencies from `Cargo.lock`. Its `flake.lock` is created by the first `nix` command
that uses it (commit it then, so everyone builds against the same nixpkgs).
