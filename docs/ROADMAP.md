# Roadmap

Decision numbers point to [DECISIONS.md](DECISIONS.md).

## Planned

- **Cryptographic signatures (D-09).** Signing with a certificate through
  poppler's NSS support, which is why NSS stays enabled in the Flatpak build.
  The drawn signature stays, and Read keeps saying plainly what each kind proves.
- **Flathub.** The Flatpak manifest is kept Flathub-shaped but isn't submitted yet.
  The Flatpak can't reach Phosphor's bus (D-19); the RPM, .deb and AppImage are
  the builds to use with Phosphor.
- **"Keep images" in Night page (D-08)**, so photos aren't inverted with the text.
- **Rendering on a worker thread (D-15)** with its own poppler document, off
  the main thread (poppler documents can't be shared across threads safely).

## Waiting on testing

- **Default PDF viewer in Petra Setup (D-18).** Not yet: Read becomes the default
  only after it has been tested, proven and published on GitHub (Dennis, 2026-12-19).

## Not planned

- **XFA forms (D-14).** Poppler can't fill them; Read says so in a banner.
- **MuPDF (D-03).** Its AGPL-3.0 licence brings network-use obligations the suite doesn't want.
