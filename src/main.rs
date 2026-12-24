// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Phosphor Read: a PDF reader that does the things people get stuck on —
//! fill forms, sign, annotate, merge, split. Part of the Phosphor suite.

mod bus;
mod dialogs;
mod fixture;
mod pages;
mod pdf;
mod profiles;
mod selftest;
mod settings;
mod theme;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;

const HELP: &str = "\
Phosphor Read — fill, sign, annotate, merge and split PDFs

Usage: phosphor-read [FILE.pdf]
       phosphor-read --selftest      run the built-in checks (no display, no network)
       phosphor-read --tool-schema   print the Phosphor bus tools (OpenAI-style JSON)
       phosphor-read --write-sample FILE.pdf [tricky|rotated|long]
                                     write a test PDF (for TESTING.md)
       phosphor-read --version
";

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--selftest") => std::process::exit(selftest::run()),
        Some("--tool-schema") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&bus::tool_schema()).unwrap_or_default()
            );
            return glib::ExitCode::SUCCESS;
        }
        Some("--write-sample") => {
            let Some(out) = args.get(1) else {
                eprintln!("usage: phosphor-read --write-sample FILE.pdf");
                return glib::ExitCode::FAILURE;
            };
            if std::path::Path::new(out).exists() {
                eprintln!("{out} already exists; not overwriting it.");
                return glib::ExitCode::FAILURE;
            }
            let tricky = |rotate| {
                fixture::tricky_pdf(fixture::Tricky {
                    rotate,
                    crop: rotate != 0,
                    xfa: rotate == 0,
                })
            };
            let data = match args.get(2).map(String::as_str) {
                Some("tricky") => tricky(0),
                Some("rotated") => tricky(90),
                Some("long") => fixture::long_pdf(500),
                _ => fixture::sample_pdf(),
            };
            return match std::fs::write(out, data) {
                Ok(()) => glib::ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    glib::ExitCode::FAILURE
                }
            };
        }
        Some("--version") | Some("-V") => {
            println!("phosphor-read {}", env!("CARGO_PKG_VERSION"));
            return glib::ExitCode::SUCCESS;
        }
        Some("--help") | Some("-h") => {
            print!("{HELP}");
            return glib::ExitCode::SUCCESS;
        }
        _ => {}
    }
    // Never run the GUI as root.
    if unsafe { geteuid() } == 0 {
        eprintln!("phosphor-read: refusing to run as root. Run it as your normal user.");
        return glib::ExitCode::FAILURE;
    }

    let app = adw::Application::builder()
        .application_id(window::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let state: Rc<RefCell<Option<Rc<window::App>>>> = Rc::default();
    {
        let state = state.clone();
        app.connect_activate(move |app| {
            if let Some(a) = state.borrow().as_ref() {
                a.win.present();
                return;
            }
            *state.borrow_mut() = Some(window::build(app, None));
        });
    }
    {
        let state = state.clone();
        app.connect_open(move |app, files, _| {
            let path: Option<PathBuf> = files.first().and_then(|f| f.path());
            let extra = files.len().saturating_sub(1);
            let existing = state.borrow().clone();
            match existing {
                Some(a) => {
                    if let Some(p) = path {
                        a.request_open(p);
                    }
                    a.win.present();
                }
                None => *state.borrow_mut() = Some(window::build(app, path)),
            }
            if extra > 0
                && let Some(a) = state.borrow().as_ref()
            {
                a.toast(&format!(
                    "Opened the first file. Read shows one PDF at a time, so {extra} more didn't open."
                ));
            }
        });
    }
    app.run()
}

unsafe extern "C" {
    fn geteuid() -> u32;
}
