// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! `phosphor-read --selftest`: exercises the main flows without a display or
//! a network. CI runs it under `unshare -rn`.

use crate::pages::{self, Job, Run};
use crate::pdf::{self, Pdf};
use crate::profiles::{self, MemoryKeys, Profile, Store};

struct T {
    pass: u32,
    fail: u32,
}

impl T {
    fn check(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.pass += 1;
            println!("PASS  {name}");
        } else {
            self.fail += 1;
            println!("FAIL  {name}: {detail}");
        }
    }
}

pub fn run() -> i32 {
    let mut t = T { pass: 0, fail: 0 };
    println!("Phosphor Read {} selftest", env!("CARGO_PKG_VERSION"));
    println!(
        "poppler {}",
        poppler::version()
            .map(|v| v.to_string())
            .unwrap_or_default()
    );
    let (dir, sample) = match crate::fixture::write_sample() {
        Ok(x) => x,
        Err(e) => {
            println!("FAIL  write sample: {e}");
            return 1;
        }
    };

    // Open and read
    let doc = match Pdf::open(&sample, None) {
        Ok(d) => d,
        Err(e) => {
            println!("FAIL  open sample: {e}");
            return 1;
        }
    };
    t.check("open: 2 pages", doc.n_pages() == 2, doc.n_pages());
    t.check(
        "title from metadata",
        doc.title() == "Phosphor Read sample",
        doc.title(),
    );
    let hits = doc.find(1, "orchard");
    t.check("search finds text on page 2", hits.len() == 1, hits.len());
    if let Some(h) = hits.first() {
        t.check(
            "search hit is near the top (top-left coords)",
            h.y < 120.0 && h.y > 60.0,
            h.y,
        );
    }
    t.check(
        "page text",
        doc.page_text(0).contains("quick brown fox"),
        "missing",
    );
    let ol = doc.outline();
    t.check(
        "outline: 2 entries with pages",
        ol.len() == 2 && ol[0].page == Some(0) && ol[1].page == Some(1),
        format!("{ol:?}"),
    );
    t.check("no XFA flagged", !doc.has_xfa, "flagged");

    // Rendering, normal and night
    let day = doc.render(0, 1.0, false);
    let night = doc.render(0, 1.0, true);
    t.check("render page", day.is_some(), "none");
    if let (Some(mut d), Some(mut n)) = (day, night) {
        let dp = d.data().map(|x| [x[0], x[1], x[2]]).unwrap_or_default();
        let np = n.data().map(|x| [x[0], x[1], x[2]]).unwrap_or_default();
        t.check(
            "day page corner is white",
            dp == [255, 255, 255],
            format!("{dp:?}"),
        );
        t.check(
            "night page corner is dark",
            np[0] < 40 && np[1] < 40 && np[2] < 40,
            format!("{np:?}"),
        );
    }

    // Forms
    let fields = doc.fields();
    t.check("3 form fields", fields.len() == 3, fields.len());
    let name = fields.iter().find(|f| f.name == "FullName");
    let agree = fields.iter().find(|f| f.name == "Agree");
    let state = fields.iter().find(|f| f.name == "State");
    t.check(
        "text field label from /TU",
        name.map(|f| f.label.as_str()) == Some("Full name"),
        "",
    );
    t.check(
        "checkbox kind",
        agree.map(|f| f.kind == pdf::FieldKind::Check) == Some(true),
        "",
    );
    t.check("choice items", state.map(|f| f.items.len()) == Some(3), "");
    if let (Some(n), Some(a), Some(s)) = (name, agree, state) {
        let r1 = doc.set_field(n.id, "Dennis Example");
        let r2 = doc.set_field(a.id, "true");
        let r3 = doc.set_field(s.id, "VA");
        t.check(
            "fill fields",
            r1.is_ok() && r2.is_ok() && r3.is_ok(),
            format!("{r1:?} {r2:?} {r3:?}"),
        );
        let bad = doc.set_field(s.id, "Narnia");
        t.check("choice refuses unknown item", bad.is_err(), "accepted");

        // Annotations
        let boxes = doc.selection_boxes(
            0,
            pdf::PtRect {
                x: 60.0,
                y: 240.0,
                w: 400.0,
                h: 20.0,
            },
        );
        t.check("selection finds glyph boxes", !boxes.is_empty(), "none");
        let hl = doc.add_highlight(0, &boxes);
        t.check("highlight", hl.is_some(), "none");
        let note = doc.add_note(0, 500.0, 80.0, "Check this clause");
        t.check("note", note.is_some(), "none");
        let sig = signature_image();
        let st = doc.add_signature_stamp(
            0,
            pdf::PtRect {
                x: 150.0,
                y: 300.0,
                w: 160.0,
                h: 50.0,
            },
            &sig,
        );
        t.check(
            "drawn signature stamp",
            st.is_ok(),
            format!("{:?}", st.err()),
        );

        // Save fence and save
        t.check(
            "fence refuses the original",
            doc.save_copy(&sample).is_err(),
            "wrote over it",
        );
        let out = pdf::suggested_copy_path(&sample, "filled");
        let saved = doc.save_copy(&out);
        t.check("save filled copy", saved.is_ok(), format!("{saved:?}"));
        let orig_bytes = std::fs::read(&sample).unwrap_or_default();
        t.check(
            "original untouched",
            orig_bytes == crate::fixture::sample_pdf(),
            "changed",
        );
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&out)
                .map(|m| m.permissions().mode() & 0o777)
                .unwrap_or(0);
            t.check("saved copy is 0600", mode == 0o600, format!("{mode:o}"));
            let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            if pages::qpdf_available() {
                t.check(
                    "saved copy is compacted (signature image compressed)",
                    size < 60_000,
                    size,
                );
            }
            let leftovers = std::fs::read_dir(&dir)
                .map(|d| {
                    d.flatten()
                        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
                        .count()
                })
                .unwrap_or(0);
            t.check("no temp files left behind", leftovers == 0, leftovers);
        }
        match Pdf::open(&out, None) {
            Ok(re) => {
                let f = re.fields();
                let v = |nm: &str| {
                    f.iter()
                        .find(|x| x.name == nm)
                        .map(|x| x.value.clone())
                        .unwrap_or_default()
                };
                t.check(
                    "reopened: name kept",
                    v("FullName") == "Dennis Example",
                    v("FullName"),
                );
                t.check("reopened: checkbox kept", v("Agree") == "true", v("Agree"));
                t.check("reopened: choice kept", v("State") == "VA", v("State"));
                let n_annots = re.page(0).map(|p| p.annot_mapping().len()).unwrap_or(0);
                // 3 widgets + highlight + note + stamp
                t.check("reopened: annotations kept", n_annots >= 6, n_annots);
                t.check(
                    "reopened: note text",
                    re.notes(0).iter().any(|(_, s)| s == "Check this clause"),
                    "",
                );
            }
            Err(e) => t.check("reopen filled copy", false, e),
        }
    }

    // Page tools through qpdf
    if pages::qpdf_available() {
        let r = |out: &str| Run {
            input: sample.clone(),
            password: None,
            n_pages: 2,
            output: dir.join(out),
        };
        let pick = pages::run(&Job::Pick { pages: vec![2, 1] }, &r("reordered.pdf"));
        let reordered = pick.is_ok()
            && Pdf::open(&dir.join("reordered.pdf"), None)
                .map(|d| d.page_text(0).contains("orchard"))
                .unwrap_or(false);
        t.check("qpdf reorder", reordered, format!("{pick:?}"));
        let del = pages::run(&Job::Delete { pages: vec![1] }, &r("deleted.pdf"));
        let one = Pdf::open(&dir.join("deleted.pdf"), None)
            .map(|d| d.n_pages())
            .unwrap_or(0);
        t.check(
            "qpdf delete",
            del.is_ok() && one == 1,
            format!("{del:?} pages={one}"),
        );
        let merge = pages::run(
            &Job::Merge {
                inputs: vec![sample.clone(), dir.join("deleted.pdf")],
            },
            &r("merged.pdf"),
        );
        let three = Pdf::open(&dir.join("merged.pdf"), None)
            .map(|d| d.n_pages())
            .unwrap_or(0);
        t.check(
            "qpdf merge",
            merge.is_ok() && three == 3,
            format!("{merge:?} pages={three}"),
        );
        let rot = pages::run(
            &Job::Rotate {
                pages: vec![1],
                degrees: 90,
            },
            &r("rotated.pdf"),
        );
        let landscape = Pdf::open(&dir.join("rotated.pdf"), None)
            .map(|d| d.size(0).0 > d.size(0).1)
            .unwrap_or(false);
        t.check("qpdf rotate", rot.is_ok() && landscape, format!("{rot:?}"));
        let split = pages::run(&Job::Split { every: 1 }, &r("split"));
        let all_exist = split
            .as_ref()
            .map(|v| v.len() == 2 && v.iter().all(|p| p.exists()))
            .unwrap_or(false);
        t.check("qpdf split (names match)", all_exist, format!("{split:?}"));
        let comp = pages::run(&Job::Compress, &r("compressed.pdf"));
        t.check("qpdf compress", comp.is_ok(), format!("{comp:?}"));
        let over = pages::run(
            &Job::Compress,
            &Run {
                output: sample.clone(),
                ..r("x")
            },
        );
        t.check(
            "qpdf jobs refuse to overwrite the input",
            over.is_err(),
            "allowed",
        );
    } else {
        println!("SKIP  page tools: qpdf is not installed");
    }

    // Autofill profiles (memory key store; the keyring is checked in the app)
    let pdir = dir.join("profiles");
    let mut store = Store::new(pdir.clone(), MemoryKeys::default());
    let mut p = Profile::new("Home");
    p.set("Full name", "Dennis Example");
    let saved = store.save(&p);
    let back = store.load(&p.id);
    t.check(
        "profile encrypt/decrypt",
        saved.is_ok() && back.as_ref().ok() == Some(&p),
        format!("{back:?}"),
    );
    let del = store.delete(&p.id);
    t.check(
        "profile delete is permanent",
        del.is_ok() && store.load(&p.id).is_err(),
        format!("{del:?}"),
    );
    t.check(
        "field guess",
        profiles::guess_key("FullName", "Full name") == Some("Full name"),
        "",
    );

    // Bus schema is valid JSON with the handoff tools
    t.check(
        "tool schema",
        crate::bus::tool_schema().as_array().map(|a| a.len() >= 5) == Some(true),
        "",
    );

    let _ = std::fs::remove_dir_all(&dir);
    println!("\n{} passed, {} failed", t.pass, t.fail);
    if t.fail == 0 { 0 } else { 1 }
}

/// A small transparent signature-like scribble, as the draw dialog makes.
pub fn signature_image() -> cairo::ImageSurface {
    let s = cairo::ImageSurface::create(cairo::Format::ARgb32, 320, 100).expect("surface");
    {
        let cr = cairo::Context::new(&s).expect("ctx");
        cr.set_source_rgb(0.05, 0.08, 0.2);
        cr.set_line_width(4.0);
        cr.move_to(10.0, 70.0);
        cr.curve_to(60.0, 10.0, 90.0, 90.0, 140.0, 40.0);
        cr.curve_to(180.0, 10.0, 220.0, 90.0, 300.0, 30.0);
        let _ = cr.stroke();
    }
    s
}
