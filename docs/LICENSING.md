# Licensing

Phosphor Read is **GPL-3.0-or-later**, copyright © 2026 Dennis Walter Godowsky. The name
and icon are trademarks under [TRADEMARKS.md](../TRADEMARKS.md) (GPL-3.0 section 7(e)).

Every dependency, its licence and how it's used:

| Component | Licence | How it's used | Compatible with GPL-3.0-or-later? |
|---|---|---|---|
| Poppler (poppler-glib) | GPL-2.0-or-later | Linked (shared library) | Yes: "or later" lets it combine under GPL-3.0 |
| poppler-rs, poppler-sys-rs | MIT | Rust bindings, compiled in | Yes |
| GTK 4, libadwaita, GLib, Pango | LGPL-2.1-or-later | Linked | Yes |
| Cairo | LGPL-2.1 or MPL-1.1 | Linked | Yes |
| libsecret | LGPL-2.1-or-later | Linked; keyring for profile keys | Yes |
| qpdf | Apache-2.0 | Separate program, not linked. The el10 RPM, AppImage and Flatpak include a copy with its licence and notice | Yes (and not combined) |
| chacha20poly1305 and RustCrypto crates | MIT OR Apache-2.0 | Compiled in; profile encryption | Yes |
| serde, serde_json, dirs, rand, async-channel… | MIT / Apache-2.0 and similar | Compiled in | Yes; full list in THIRD-PARTY.md |
| Inter | OFL-1.1 | Icon letters converted to outlines at build time; no font file shipped | Yes |

`build-aux/gen-third-party.sh` regenerates the crate table in THIRD-PARTY.md from
Cargo.lock and **fails** if a crate's licence isn't on the reviewed allow-list. CI runs
it on every push.

## Not used

- **MuPDF (AGPL-3.0)**: avoided on purpose. AGPL's network-use clause would put
  obligations on anyone who ever served the app over a network, which the suite doesn't
  want (DECISIONS.md D-03).
- **pdf.js**: not needed for a native app.

## Distributing builds

- **AppImage**: bundles GTK, libadwaita, poppler, libsecret and qpdf from Ubuntu 24.04.
  `collect-licenses.sh` copies each bundled library's licence files into the AppImage and
  lists them in `BUNDLED-LIBRARIES.txt`. Release builds (`WITH_SOURCES=1`) also publish
  the matching source packages next to the AppImage (LGPL-2.1 §4, GPL-3.0 §6).
- **Flatpak**: poppler and qpdf are built from their upstream release tarballs (URLs and
  SHA-256 in the manifest).
- **RPM / .deb / PKGBUILD**: link the distro's own libraries; Rust crates are vendored and
  listed in THIRD-PARTY.md, which is installed as a licence file.
