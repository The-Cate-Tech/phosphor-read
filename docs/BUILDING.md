# Building Phosphor Read

## Quick

```bash
make deps     # asks before each change
make
make test
make install PREFIX=~/.local     # or: sudo make install
```

## What you need

| | Rocky / RHEL 10 | Fedora | Debian / Ubuntu | Arch |
|---|---|---|---|---|
| GTK 4.12+ | gtk4-devel | gtk4-devel | libgtk-4-dev | gtk4 |
| libadwaita 1.5+ | libadwaita-devel (CRB) | libadwaita-devel | libadwaita-1-dev | libadwaita |
| poppler-glib 22.07+ | poppler-glib-devel (CRB) | poppler-glib-devel | libpoppler-glib-dev | poppler-glib |
| libsecret | libsecret-devel | libsecret-devel | libsecret-1-dev | libsecret |
| qpdf (page tools) | qpdf | qpdf | qpdf | qpdf |
| Rust 1.92+ | rust-toolset or rustup | rust | rustup | rust |

**Rocky 10:** two of these live in CRB, an official Rocky repo of build-time packages:

```bash
sudo dnf config-manager --set-enabled crb
```

**Rust:** if your distro's Rust is older than 1.92, install rustup's toolchain for your
user (`https://rustup.rs`). Nothing in the build downloads anything else.

## Packages

| | Command | Output |
|---|---|---|
| Tarballs | `make dist` | `dist/phosphor-read-<v>.tar.gz`, `-vendored.tar.xz`, `SHA256SUMS` |
| RPM (reference) | `rpmbuild -ta dist/phosphor-read-<v>-vendored.tar.xz` | `~/rpmbuild/RPMS/x86_64/` |
| RPM with rustup's Rust | add `--define '_rust_from_path 1'` | |
| .deb | unpack the vendored tarball, `cp -r packaging/debian debian`, `dpkg-buildpackage -b -us -uc` | `../*.deb` |
| Arch | `cd packaging/arch && makepkg` (after a release exists) | `.pkg.tar.zst` |
| AppImage | `make appimage` (Ubuntu 24.04 host) | `build-aux/appimage/Phosphor-Read-<v>-x86_64.AppImage` |
| Flatpak | `make flatpak` | installs for your user |

`make dist` needs a clean git tree (the tarball is made from HEAD). The vendored tarball
contains every crate and a `.cargo/config.toml` that points cargo at them, so RPM, .deb
and Arch builds work with no network.

Tagging `vX.Y.Z` on GitHub runs `.github/workflows/release.yml`, which builds all of the
above and attaches them, plus one SHA256SUMS, to the release.

## Icon

`make icons` regenerates the SVG and all PNG sizes from `tools/make-icon.py`. It needs
`python3-fonttools`, Inter Bold and `rsvg-convert`. The output is committed, so normal
builds don't need any of that.

## Flathub later

The manifest lets cargo download crates at build time (`--share=network`), which Flathub
forbids. Before submitting, generate `cargo-sources.json` with
`flatpak-cargo-generator.py Cargo.lock` and swap it in as a source.
