# Changelog

## 0.1.1 — 2026-12-23

- The RPM installs on a standard Rocky, Alma or RHEL 10. 0.1.0 stopped with "nothing provides
  qpdf" there, because qpdf is in the CRB repository, which is off by default. It is now
  recommended instead of required: Fedora still installs it by itself, and on Rocky the page
  tools (merge, split, rotate, compress) turn on after `sudo dnf install --enablerepo=crb qpdf`.
- Store listing: shorter summary, brand colours, new pictures.

## 0.1.0 — 2026-12-19

First release.

- Viewing: continuous pages, zoom and fit width, thumbnails, outline, search with
  match count, Night page (dark page, light text; the file isn't changed).
- Forms: fill text, checkbox, radio and list fields on the page; save a copy as
  `<name> (filled).pdf`. The original is never overwritten. XFA forms get a plain
  "not supported" banner.
- Marks: highlight, notes, drawn signature stamp; Ctrl+Z undoes any of them.
- Autofill profiles: opt-in, encrypted per profile with keys in the desktop keyring,
  previewed before filling, permanent delete (crypto-erase).
- Page tools via qpdf: merge, split, reorder/extract, rotate, delete, lossless compress.
- Phosphor Link (opt-in): local socket with `open`, `text`, `summarise_request`, `fields`,
  `propose_fill`, `show_answer`; `--tool-schema`.
- Saved copies are 0600 and compacted with qpdf.
- `--selftest` (42 checks, runs offline), `--write-sample`.
- Packages: AppImage, RPM (el10), .deb, Flatpak, Arch PKGBUILD, source and vendored tarballs.
