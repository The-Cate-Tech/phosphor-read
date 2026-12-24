# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
#
# RPM for RHEL 10 / Rocky 10 / AlmaLinux 10 and Fedora (Copr-ready).
# The reference build: on a clean Rocky 10.3,
#   make dist                                  (or download the -vendored tarball)
#   rpmbuild -ta dist/phosphor-read-0.1.2-vendored.tar.xz
# Builds offline from the vendored crates; no network during the build.
#
# Rocky 10: poppler-glib-devel and libadwaita-devel are in CRB
#   sudo dnf config-manager --set-enabled crb
#
# Rust: needs 1.92+. If the distro's rust-toolset is older, install rustup's
# stable toolchain and build with --define '_rust_from_path 1'.

%bcond_without check

# The carried qpdf program is the distribution's own file, so its build ID is the same as in the
# qpdf package. Linking it in /usr/lib/.build-id too made the two packages conflict (0.1.1).
%global _build_id_links none

# The release profile strips the binary (Cargo.toml: strip = true), so there
# is no debug info for rpmbuild to split out; without this the build fails on
# an empty debugsource package.
%global debug_package %{nil}

Name:           phosphor-read
Version:        0.1.2
Release:        1%{?dist}
Summary:        Fill, sign and annotate PDFs
# Phosphor Read is GPL-3.0-or-later; the bundled (vendored, statically linked)
# Rust crates are MIT/Apache-2.0 and similar, listed in THIRD-PARTY.md.
License:        GPL-3.0-or-later AND MIT AND Apache-2.0 AND (MIT OR Apache-2.0) AND Unicode-3.0 AND BSD-3-Clause
URL:            https://github.com/The-Cate-Tech/phosphor-read
Source0:        %{url}/releases/download/v%{version}/%{name}-%{version}-vendored.tar.xz

ExclusiveArch:  %{rust_arches}

%if ! 0%{?_rust_from_path}
BuildRequires:  cargo >= 1.92
BuildRequires:  rust >= 1.92
%endif
BuildRequires:  gcc
BuildRequires:  make
BuildRequires:  pkgconfig(gtk4) >= 4.12
BuildRequires:  pkgconfig(libadwaita-1) >= 1.5
BuildRequires:  pkgconfig(poppler-glib) >= 22.07
BuildRequires:  pkgconfig(libsecret-1)
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib
BuildRequires:  qpdf

Requires:       gtk4%{?_isa} >= 4.12
Requires:       libadwaita%{?_isa} >= 1.5
Requires:       poppler-glib%{?_isa} >= 22.07
Requires:       libsecret%{?_isa}
# GTK 4 stops at start without libGLESv2.so.2 but doesn't ask for it.
Requires:       libglvnd-gles%{?_isa}
# Page tools (merge, split, rotate, compress) and saving run the qpdf program. On EL10 its library
# is in AppStream but the program is only in CRB, which is off by default. So there this package
# carries the program (20 kB, unmodified, from the distribution's qpdf package) and uses the
# system's library, which keeps getting the system's security updates.
%if 0%{?rhel}
Requires:       qpdf-libs%{?_isa}
Provides:       bundled(qpdf) = %(rpm -q --qf '%%{version}' qpdf 2>/dev/null || echo 0)
%else
Requires:       qpdf
%endif
Requires:       hicolor-icon-theme

%description
Phosphor Read is a PDF reader that does the things people get stuck on:
fill forms and save a filled copy (the original is never changed), place a
drawn signature, highlight and add notes, and merge, split, reorder, rotate,
delete or compress pages. Night page shows a dark page with light text.
Optional autofill profiles are off by default, encrypted, with their keys in
the desktop keyring, and easy to erase. No telemetry, no account.

%prep
%autosetup

%build
export CARGO_HOME="$PWD/.cargo-home"
cargo build --release --offline --frozen

%install
%make_install PREFIX=%{_prefix} CARGO_FLAGS="--offline --frozen"
%if 0%{?rhel}
install -Dm755 %{_bindir}/qpdf %{buildroot}%{_libexecdir}/%{name}/qpdf
mkdir -p licenses-qpdf
cp %{_datadir}/licenses/qpdf-libs/* licenses-qpdf/
%endif
# %%license below installs these itself
rm -rf %{buildroot}%{_datadir}/licenses/%{name}

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/io.github.the_cate_tech.PhosphorRead.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/io.github.the_cate_tech.PhosphorRead.metainfo.xml
%if %{with check}
%{buildroot}%{_bindir}/phosphor-read --selftest
%endif

%files
%license LICENSE THIRD-PARTY.md TRADEMARKS.md
%doc README.md CHANGELOG.md docs/PRIVACY.md docs/DECISIONS.md docs/LICENSING.md
%if 0%{?rhel}
%license licenses-qpdf
%{_libexecdir}/%{name}/
%endif
%{_bindir}/phosphor-read
%{_datadir}/applications/io.github.the_cate_tech.PhosphorRead.desktop
%{_metainfodir}/io.github.the_cate_tech.PhosphorRead.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/io.github.the_cate_tech.PhosphorRead.*

%changelog
* Thu Dec 24 2026 Dennis Walter Godowsky - 0.1.2-1
- Installs beside qpdf and qpdf-libs, which 0.1.1 conflicted with
- Uses the system's qpdf library; only the small qpdf program is carried

* Wed Dec 23 2026 Dennis Walter Godowsky - 0.1.1-1
- Carry qpdf on RHEL and its rebuilds, so Read installs and works fully on a standard system
- Form fields sit in the right place on rotated pages; many other fixes, see CHANGELOG.md
- Version and credit line at the bottom of the window
- Store listing: shorter summary, brand colours, new pictures

* Sat Dec 19 2026 Dennis Walter Godowsky - 0.1.0-1
- First release
