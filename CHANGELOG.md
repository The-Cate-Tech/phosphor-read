# Changelog

## 0.1.2 — 2026-12-24

- The RPM installs on computers that already have qpdf or its library, which is most Rocky, Alma
  and RHEL 10 desktops, because printing uses it. 0.1.1 stopped there with "conflicts with file
  from package qpdf-libs". Nothing was changed on computers where it stopped.
- The RPM now uses the system's qpdf library, so security fixes for it arrive with system updates.

## 0.1.1 — 2026-12-23

**If you signed anything with 0.1.0 on Rocky, RHEL or Alma 10, open the saved copy and check it.**
There, the signature showed on screen but the saved file had a "Draft" stamp in its place.

Fixed: things that ended up wrong in a form
- Signatures are saved correctly with every version of Poppler, not only the newer ones.
- Form fields sit in the right place on rotated pages (many scans).
- A dropdown with nothing chosen says so, instead of showing its first item while saving nothing.
- Length limits are kept. Dropdowns you can also type into accept typing. Radio buttons can't be
  switched off by clicking them again.
- Forms that carry both normal and XFA fields (as IRS forms do) are no longer reported as
  unsupported, and the saved copy drops the old XFA data that made Adobe Reader show it empty.
- Autofill no longer puts your details in boxes about someone else (landlord, spouse, employer,
  emergency contact), and fills "City, state, ZIP" boxes as one line.

Fixed: work that could be lost
- Ctrl+Z while typing undoes typing. It used to remove your last signature or highlight.
- Opening another file and backing out no longer forgets that you have unsaved changes.
- "Save Copy" when closing now goes on to close.
- Saving is all or nothing, works with very long file names, and always ends in .pdf.
- The original is protected under a second name too (hard links, and the Flatpak's file paths).

Fixed: moving around
- Search scrolls to the word, not only to its page. Zooming keeps your place.
- The page number and thumbnails stay right in long documents with mixed page sizes.
- Heavy pages are drawn in the background, so scrolling and typing stay smooth, and high zoom no
  longer uses gigabytes of memory.
- Dragging from the end of one line back to the next selects what you dragged over.
- The window stays responsive while the keyring asks for its password.

New
- The RPM carries qpdf on Rocky, Alma and RHEL 10, so it installs from GNOME Software and the page
  tools work without adding anything.
- "Sign here" fields: click one to sign in it. The other tools now work on top of form fields.
- Page Up, Page Down, Home, End, Ctrl+scroll to zoom, Ctrl+C for selected text, Ctrl+Q.
- The Flatpak builds with every version of flatpak-builder.
- Narrow windows work. Page tools work on locked PDFs you have open.
- A notice when a PDF carries someone's digital signature, which editing a copy would affect.
- Name, version and credit along the bottom of the window.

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
