# Testing

## Automatic

```bash
cargo test --locked                      # unit tests
./target/release/phosphor-read --selftest  # 156 checks, no display needed
unshare -rn ./target/release/phosphor-read --selftest   # same, with no network
```

The selftest writes a small form to a private temp folder and checks: opening, search
coordinates, outline, day and Night rendering, all three field types, fill and reopen,
highlight / note / signature stamp survive a save, the save fence (including through a
symlink), 0600 on saved copies, size compaction, no temp files left, every qpdf job and
its refusal to overwrite inputs, profile encryption and permanent delete, and the bus
schema.

## Manual checklist

Get a test form with `phosphor-read --write-sample ~/sample.pdf`, plus at least one real
tax form (e.g. IRS W-9, AcroForm), one long PDF (300+ pages), one scanned PDF, one locked
PDF and one XFA form.

Run on clean containers of Rocky 10.3, Fedora, Arch and Debian stable, then on Petra.

### Viewing
- [ ] Open from the button, Ctrl+O, drag-and-drop, the file manager ("Open With") and the command line
- [ ] Locked PDF asks for its password; a wrong one says so and asks again
- [ ] Scroll a 300-page PDF quickly: no long stalls, the page counter follows
- [ ] Zoom in/out (Ctrl+= / Ctrl+−), Fit (Ctrl+0); window resize refits in Fit mode
- [ ] Thumbnails: click jumps to the page; current page is outlined in green
- [ ] Outline: entries jump to the right page; "No Outline" when there is none
- [ ] Search: matches outlined, current one filled, "n of m", Enter / Shift+Enter, Escape closes
- [ ] Night page (Ctrl+Shift+N): dark page, light text, fields readable; the file on disk is unchanged
- [ ] "Use Desktop Colours" switches to the system light/dark look and back

### Forms
- [ ] Type into text fields, tick checkboxes and radio buttons, pick from lists
- [ ] Save Copy suggests `<name> (filled).pdf` next to the original
- [ ] Picking the original's own name is refused with a plain message
- [ ] The saved copy opens in another viewer (Evince/Okular/Firefox) with the values
- [ ] Saved copy is mode 0600 (`stat -c %a`)
- [ ] XFA form shows the "can't fill XFA" banner
- [ ] Closing with unsaved changes asks: Cancel / Discard / Save Copy

### Marks and signature
- [ ] Select text → Copy, Highlight; Highlight tool highlights directly
- [ ] Note tool: click, type, Add Note; clicking a note in Select shows its text
- [ ] Sign with no signature opens the pad; draw, Use Signature, click to place, drag to size
- [ ] "Keep this signature" off by default; when on, the PNG is 0600
- [ ] Ctrl+Z removes the last mark; thumbnails update
- [ ] Marks survive save and show in other viewers

### Autofill profiles
- [ ] Off by default; no profile folder exists until it's turned on
- [ ] With the keyring locked or missing, turning it on fails with a plain message and stays off
- [ ] Create a profile, fill values, Enter saves ("Saved …" toast)
- [ ] Profile file is 0600, folder 0700, and `strings` shows no values
- [ ] Fill From Profile shows a preview; unticked rows aren't filled; Ctrl+Z undoes the fill
- [ ] Save Answers to Profile previews what will be kept
- [ ] Delete a profile: confirmation explains permanence; the keyring entry is gone (Seahorse)
- [ ] Delete all profiles; delete saved signature

### Page tools (Ctrl+P)
- [ ] Keep pages "3,1,2" reorders; "2-z" extracts; Delete removes; Rotate 90/180/270
- [ ] Split every N pages into a folder; refuses a folder that already has those names
- [ ] Compress shows before → after sizes, and "(already compact)" when nothing shrinks
- [ ] Merge: add files, reorder, remove, merge into a new file
- [ ] Unsaved changes: the dialog explains page tools use the file on disk
- [ ] Without qpdf installed, the dialog says how to install it

### Phosphor link
- [ ] Off by default; no socket exists
- [ ] Turning it on creates `$XDG_RUNTIME_DIR/phosphor-read.sock` with mode 0600
- [ ] `fields` lists names and `filled`, never values
- [ ] `propose_fill` shows the preview and replies only after Fill / Don't Fill
- [ ] `open` asks first; non-PDF and relative paths are refused
- [ ] `show_answer` is labelled "AI OUTPUT" with the page and a Go to Page button
- [ ] "Ask Phosphor" on a selection sends `explain_request` with the page number
- [ ] Journal has IDs and keys, no values, mode 0600

### Packages
- [ ] Icon ("PDF-Sign" page) appears in the app grid, the about dialog, the window, and
      for the AppImage file itself, on every package format
- [ ] Searching "PDF", "Read" or "PDF-Sign" in the launcher finds it
- [ ] `rpmbuild -ta phosphor-read-<v>-vendored.tar.xz` on clean Rocky 10.3 builds with no network
- [ ] `.deb` installs on Debian stable; `PKGBUILD` builds with `makepkg`; Flatpak runs
- [ ] `sha256sum -c SHA256SUMS` passes
