# Decisions

Numbered, with reasons. New decisions get the next number; changed decisions get a new
entry that points back.

**D-01 Stack: Rust + GTK 4 / libadwaita (GTK 4.12, adw 1.5 floor).** Suite default for new
apps. Builds on Rocky 10, Debian stable and Arch from distro packages.

**D-02 Poppler (poppler-glib) for rendering, text, forms, annotations and saving.**
GPL-2.0-or-later, so linking from a GPL-3.0-or-later program is fine. Rocky 10 ships it.
Bindings: `poppler-rs` 0.26 plus `poppler-sys-rs` for the parts the safe bindings don't
cover yet (stamp images, highlight quadrilaterals, outline actions, mapping structs).
Those calls are in `src/pdf.rs` only, each with a comment.

**D-03 No MuPDF.** AGPL-3.0 would add network-use obligations the suite doesn't want.
pdf.js isn't needed in a native app.

**D-04 Page tools run qpdf as a separate program.** qpdf is Apache-2.0; running it rather
than linking keeps the boundary simple, and it's packaged everywhere. Exit code 3
(warnings) is treated as success; 2 is an error shown to the user verbatim.

**D-05 The original is never overwritten.** `guard_not_original` resolves symlinks on
both sides and refuses. This covers saving, every page tool and anything Phosphor
proposes. Users who want to replace the original can do it in their file manager.
Default names: `<name> (filled).pdf`, `(signed)`, `(annotated)`, `(merged)`, `(pages)`,
`(rotated)`, `(compressed)`, numbered if taken.

**D-06 Saved copies are 0600.** Filled forms are personal; private by default on shared
machines.

**D-07 Saved copies go through qpdf when it's present.** Poppler writes stamp images
(drawn signatures) uncompressed: a one-page form with a signature came out at 690 KB.
Passing the copy through qpdf (`--object-streams=generate --compress-streams=y`) brought
it under 60 KB with no quality change. If qpdf is missing, the poppler output is kept
as-is. The selftest checks the size.

**D-08 Night page remaps lightness after rendering.** Each pixel's HSL lightness is
inverted (hue kept), then mapped onto the suite's page (`#111318`) and text (`#e3e6ec`)
tokens from Phosphor Mic. Matches Doc Doc's "Night sheet". The file isn't touched. Photos
get inverted too; a "keep images" option can come later.

**D-09 Drawn signature first, cryptographic signatures later.** v0.1 places a drawn
stamp and says in plain words what it does and doesn't prove. Poppler's NSS signing is
the plan for "Later"; NSS is kept enabled in the Flatpak's poppler for that reason.

**D-10 Autofill profiles in v0.1, opt-in** (Dennis, 2026-12-19). The question was whether
storing personal data locally is worth it. Dennis's answer: offer it, off by default,
under a clear "Manage autofill profiles" screen, easy to erase, with the permanence of
deletion explained. That makes the trade-off the user's, fairly warned.

**D-11 Profiles are encrypted with per-profile keys in the keyring (crypto-erase).**
0600 alone doesn't make deletion permanent: SSDs and CoW filesystems keep old blocks.
Each profile gets a random key in the Secret Service; deleting removes the key first, so
leftovers can't be read. Turning autofill on fails plainly if no keyring answers, rather
than storing data unprotected.

**D-12 Fill values come only from the user or their profile.** Field matching is a fixed
word list in code (`profiles::guess_key`), and the bus's `propose_fill` takes profile
*keys*, not values. Every fill is previewed and undoable. Facts from code, words from
the model (suite rule).

**D-13 The bus shares field names, not field values.** A local model doesn't need what
the user typed to say which field takes a name. The journal stores field IDs and keys
only.

**D-14 XFA forms: say so.** Poppler can't fill XFA. Read scans for `/XFA` and shows a
banner instead of letting fields silently not work.

**D-15 Virtualised page list.** `GtkListView` with one row per page, so 500-page PDFs
only build widgets for what's on screen. Rendering is synchronous on the main thread
with a 12-page cache; moving it to a worker thread with its own poppler document is a
later improvement (poppler documents aren't shared across threads safely).

**D-16 Form widgets sit over the page.** Text, checkbox, radio and list fields are real
GTK widgets placed over the field rectangles, so typing works like any app. They're
styled to sit on paper (and on the Night page) with the suite's green underline.

**D-17 Icon: a black document page with "PDF-Sign" in green** (Dennis, 2026-12-19). It
replaces the handoff's clipboard and "Read". "PDF-Sign" is 8 characters, one over the
suite's 7-character rule; Dennis chose it. It's readable at 48 px (checked), and at 16
and 24 px the word is dropped (rule 3). Letters are Inter Bold converted to outlines at
build time, so no font is needed to draw the icon. The same icon ships in the AppImage
(.DirIcon too), tarballs, .deb, Flatpak, RPM and Arch package. The .desktop file names
the app "Phosphor Read" and lists both "Read" and "PDF-Sign" as keywords, so searching
for either finds it.

**D-18 Petra Setup default PDF viewer: not yet** (Dennis, 2026-12-19). Read becomes the
default only after it has been tested, proven, and pushed on GitHub.

**D-19 Flatpak: portals, no home access; bus not reachable.** Files come through the
file-chooser portal. The bus socket is inside the sandbox's private runtime dir, so
Phosphor on the host can't reach it; the RPM, .deb and AppImage builds are the ones to
use with Phosphor for now. Poppler 25.12 and qpdf 12.2 are built as modules.

**D-20 Rust 1.92 minimum.** Set by poppler-rs 0.26 / libsecret 0.9 / gtk4-rs 0.11.
Debian stable's rustc is older, so the .deb build uses a rustup toolchain. If Rocky's
rust-toolset is older, the spec builds with rustup's toolchain via
`--define '_rust_from_path 1'`.

**D-21 Command name `phosphor-read`.** Checked: no shell builtin or common package uses it.

**D-22 Never run as root.** The binary refuses (suite rule). Read needs no privileged
steps, so there's no polkit helper.

**D-23 The RPM for Rocky and RHEL carries qpdf** (2026-12-23). On EL10 qpdf is only in CRB, which
is off by default, so requiring it made 0.1.0 impossible to install from GNOME Software. Only
recommending it would leave page tools greyed out until someone used a terminal. So the el10
package includes the distribution's unmodified `qpdf` and `libqpdf` (3 MB, Apache-2.0, licence and
notice included) in `/usr/libexec/phosphor-read`. The system's qpdf is used when there is one,
because it gets the system's security updates; the carried one is only as new as our last build, so
**a qpdf security fix means a new Read release**. On Fedora qpdf is simply required.

**D-24 Older Poppler loses a stamp's picture** (2026-12-23). With 24.02, changing anything on a
stamp after giving it an image saves it without the image. The image is now set last. The selftest
compares pixels of the page on screen with the saved file, for every kind of mark, because 0.1.0's
check only asked whether a stamp was there.

**D-25 Rotated form fields are matched to their annotations** (2026-12-23). Poppler reports field
rectangles before /Rotate and doesn't expose the angle. Each field is also a widget annotation,
whose rectangle is correct, so Read picks the turn that lines them up.

**D-26 XFA is removed from saved copies of hybrid forms** (2026-12-23). Otherwise Adobe Reader
prefers the untouched XFA and shows an empty form. Done with qpdf, which also finds XFA inside
compressed objects. The original keeps its XFA. A digitally signed file skips qpdf entirely, since
rewriting it would break the signature. This replaces part of D-14.

**D-27 No typing-to-search** (2026-12-23). In a form app, stray typing opened search. Ctrl+F does it.

**D-28 Carry only the qpdf program, not its library** (2026-12-24, changes D-23). 0.1.1's RPM also
carried `libqpdf`, and both files' build-ID links clashed with Rocky's qpdf packages. That hit most
desktops, because printing (libcupsfilters) needs `qpdf-libs`. The library turned out to be in
AppStream; only the program is in CRB. So the el10 RPM requires `qpdf-libs`, carries the 20 kB
program and makes no build-ID links. Library security fixes now come from the system, so D-23's
"a fix means a new Read release" no longer applies to them. The RPM is now tested on systems with
no qpdf, with only the library, with the full package, and with qpdf added or removed afterwards.
