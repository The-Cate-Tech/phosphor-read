<p align="center">
  <img src="data/icons/hicolor/256x256/apps/io.github.the_cate_tech.PhosphorRead.png" width="128" alt="Phosphor Read icon: a black page with PDF-Sign in green">
</p>

# Phosphor Read

A PDF reader that does the things people actually get stuck on: **fill forms, sign,
annotate, merge, split.** No account, no telemetry, and nothing leaves your computer
unless you send it. Part of the Phosphor suite from Cate-Tech.

![A rental form being filled in](docs/screenshots/form.png)

## What it does

- **Fill forms** — tax, lease, school, medical. Type straight into the fields on the page
  and save a filled copy. **Your original file is never changed**: saves go to
  `<name> (filled).pdf` (or `(signed)` / `(annotated)`) and Read refuses to write over
  the file you opened.
- **Sign** — draw your signature once and place it. Read says plainly what a drawn
  signature proves (intent, like ink on paper) and what it doesn't (who signed, or that
  the file wasn't changed afterwards). Cryptographic signatures come in a later version.
- **Highlight and add notes**, and undo any of them with Ctrl+Z.
- **Autofill profiles (optional, off by default)** — keep the name, address and phone
  you retype on every form. Encrypted, with their keys in your desktop keyring, and
  easy to erase for good. See [Privacy](docs/PRIVACY.md).
- **Page tools** — merge, split, reorder, rotate, delete pages, compress (lossless).
- **Night page** — a dark page with light text for reading at night. The file isn't changed.
- **Search, page thumbnails and the document's outline.**
- **XFA forms** — Read can't fill these, and says so in a banner instead of failing silently.

| Night page and search | Page tools | Drawn signature |
|---|---|---|
| ![](docs/screenshots/night-search.png) | ![](docs/screenshots/page-tools.png) | ![](docs/screenshots/signature.png) |

## Phosphor and local models (optional)

Turn on **Phosphor Link** in the main menu and Phosphor (or another local model runner)
can read the open PDF's text, explain a passage you select ("Ask Phosphor"), summarise a
long PDF with page citations, and suggest which form field takes which autofill entry.

It **only proposes**. You see every suggested fill in a preview and approve it; the model
never supplies values (they come from your profile) and never sees what you typed.
Answers are shown labelled as AI output, with the page they came from. Off by default,
local only: a socket in `$XDG_RUNTIME_DIR` that only your user can open.

![Phosphor's suggested fill, waiting for approval](docs/screenshots/phosphor-fill-preview.png)

`phosphor-read --tool-schema` prints the tools (`open`, `text`, `summarise_request`,
`fields`, `propose_fill`, `show_answer`) as OpenAI-style function definitions.

## Install

On Rocky, Alma and RHEL 10, and on Fedora, add the Phosphor repository once:

```bash
sudo dnf install https://the-cate-tech.github.io/phosphor-packages/phosphor-repo.rpm
```

Then open **Software**, search for **Phosphor** and install Phosphor Read, or:

```bash
sudo dnf install phosphor-read
```

Updates arrive with your other system updates.

Rocky / RHEL 10 is the main target and is tested first. Every release has:

| Package | For |
|---|---|
| `phosphor-read-<v>-1.el10.x86_64.rpm` | Rocky, RHEL, Alma 10 (Fedora: build from the spec) |
| `phosphor-read_<v>-1_amd64.deb` | Debian stable, Ubuntu 24.04+ |
| `Phosphor-Read-<v>-x86_64.AppImage` | Anything with glibc 2.39+ |
| `phosphor-read.flatpak` | Flatpak (not on Flathub yet) |
| `PKGBUILD` | Arch (AUR-ready) |
| `phosphor-read-<v>.tar.gz`, `-vendored.tar.xz` | Source; the vendored one builds offline |
| `SHA256SUMS` | Check your download: `sha256sum -c SHA256SUMS --ignore-missing` |

The page tools use **qpdf**, and every package brings it.

### Build from source

```bash
make deps        # installs build dependencies, asks first (enables CRB on Rocky)
make             # release build
make test        # unit tests + --selftest
make install PREFIX=~/.local   # just for you, no sudo
```

Details, including the Rust version and Rocky's CRB repository, are in
[docs/BUILDING.md](docs/BUILDING.md).

## Keyboard

Ctrl+O open · Ctrl+S save a copy · Ctrl+F search · Ctrl+Z undo · Ctrl+= / Ctrl+− zoom ·
Ctrl+0 fit width · Ctrl+Shift+N night page · F9 sidebar · Ctrl+P page tools ·
Alt+1…4 Select / Highlight / Note / Sign.

## Docs

[Privacy](docs/PRIVACY.md) · [Decisions](docs/DECISIONS.md) · [Licensing](docs/LICENSING.md) ·
[Testing](docs/TESTING.md) · [Roadmap](docs/ROADMAP.md) · [Building](docs/BUILDING.md) · [Changelog](CHANGELOG.md) ·
[Trademarks](TRADEMARKS.md) · [Third-party software](THIRD-PARTY.md)

## Licence

GPL-3.0-or-later. Copyright © 2026 Dennis Walter Godowsky. The name "Phosphor Read" and
its icon are trademarks; forks rename (see [TRADEMARKS.md](TRADEMARKS.md)).
