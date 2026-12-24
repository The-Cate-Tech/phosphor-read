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
            pdf::Drag {
                from: (60.0, 240.0),
                to: (460.0, 260.0),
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

    tricky_forms(&mut t, &dir);
    saved_looks_the_same(&mut t, &dir);
    long_documents(&mut t, &dir);
    marks(&mut t, &dir, &sample);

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

/// Average colour (r, g, b) of a page region, in points.
fn avg(doc: &Pdf, page: i32, r: pdf::PtRect) -> (f64, f64, f64) {
    let Some(mut s) = doc.render(page, 2.0, false) else {
        return (0.0, 0.0, 0.0);
    };
    let (w, h, stride) = (s.width(), s.height(), s.stride() as usize);
    let Ok(d) = s.data() else {
        return (0.0, 0.0, 0.0);
    };
    let (x0, y0) = (
        ((r.x * 2.0) as i32).clamp(0, w - 1),
        ((r.y * 2.0) as i32).clamp(0, h - 1),
    );
    let (x1, y1) = (
        (((r.x + r.w) * 2.0) as i32).clamp(x0 + 1, w),
        (((r.y + r.h) * 2.0) as i32).clamp(y0 + 1, h),
    );
    let (mut a, mut n) = ((0.0, 0.0, 0.0), 0.0);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = y as usize * stride + x as usize * 4;
            a.0 += d[i + 2] as f64;
            a.1 += d[i + 1] as f64;
            a.2 += d[i] as f64;
            n += 1.0;
        }
    }
    (a.0 / n, a.1 / n, a.2 / n)
}

/// Everything the user places must land where they see it, on rotated and
/// cropped pages too.
fn geometry(t: &mut T, dir: &std::path::Path, rotate: i32, crop: bool) {
    let tag = format!("rotate {rotate}{}", if crop { " + crop" } else { "" });
    let f = dir.join(format!("geo-{rotate}-{crop}.pdf"));
    let o = crate::fixture::Tricky {
        rotate,
        crop,
        xfa: false,
    };
    let _ = std::fs::write(&f, crate::fixture::tricky_pdf(o));
    let doc = match Pdf::open(&f, None) {
        Ok(d) => d,
        Err(e) => return t.check(&format!("{tag}: open"), false, e),
    };
    let fields = doc.fields();
    let over = fields.iter().find(|x| x.name == "OverBox").map(|x| x.rect);
    if let Some(r) = over {
        let c = avg(&doc, 0, r);
        t.check(
            &format!("{tag}: field sits on its box"),
            c.0 > 240.0 && c.1 < 30.0,
            format!("{r:?} {c:?}"),
        );
    } else {
        t.check(&format!("{tag}: field found"), false, "missing");
    }
    let hits = doc.find(0, "TARGETWORD");
    let Some(h) = hits.first().copied() else {
        return t.check(&format!("{tag}: search"), false, "no hit");
    };
    let before = avg(&doc, 0, h);
    t.check(
        &format!("{tag}: search box is on the word"),
        before.0 < 235.0,
        format!("{h:?} {before:?}"),
    );
    let sel = doc.selection_boxes(0, pdf::Drag::over(h));
    t.check(
        &format!("{tag}: selecting the word finds it"),
        !sel.is_empty(),
        "none",
    );
    let text = doc.text_between(0, pdf::Drag::over(h));
    t.check(
        &format!("{tag}: copied text"),
        text.contains("TARGET"),
        text,
    );
    if !sel.is_empty() {
        doc.add_highlight(0, &sel);
        let c = avg(&doc, 0, h);
        t.check(
            &format!("{tag}: highlight is on the word"),
            c.1 > c.0 + 30.0,
            format!("{c:?}"),
        );
    }
    let spot = pdf::PtRect {
        x: 60.0,
        y: 80.0,
        w: 100.0,
        h: 40.0,
    };
    let img = cairo::ImageSurface::create(cairo::Format::ARgb32, 200, 80).expect("surface");
    {
        let cr = cairo::Context::new(&img).expect("ctx");
        cr.set_source_rgb(0.0, 0.0, 1.0);
        let _ = cr.paint();
    }
    let _ = doc.add_signature_stamp(0, spot, &img);
    let c = avg(&doc, 0, spot);
    t.check(
        &format!("{tag}: signature lands where placed"),
        c.2 > 230.0 && c.0 < 40.0,
        format!("{c:?}"),
    );
    doc.add_note(0, 300.0, 100.0, "note");
    let n = doc.notes(0);
    let ok = n
        .first()
        .map(|(r, _)| (r.x - 300.0).abs() < 6.0 && (r.y - 100.0).abs() < 6.0)
        .unwrap_or(false);
    t.check(
        &format!("{tag}: note lands where clicked"),
        ok,
        format!("{n:?}"),
    );
}

fn tricky_forms(t: &mut T, dir: &std::path::Path) {
    for r in [0, 90, 180, 270] {
        geometry(t, dir, r, false);
        geometry(t, dir, r, true);
    }
    let f = dir.join("tricky.pdf");
    let _ = std::fs::write(
        &f,
        crate::fixture::tricky_pdf(crate::fixture::Tricky {
            xfa: true,
            ..Default::default()
        }),
    );
    let Ok(doc) = Pdf::open(&f, None) else {
        return t.check("tricky form opens", false, "no");
    };
    t.check("XFA spotted", doc.has_xfa, "missed");
    let fields = doc.fields();
    let radios: Vec<_> = fields
        .iter()
        .filter(|x| x.kind == pdf::FieldKind::Radio)
        .collect();
    if radios.len() == 2 {
        let _ = doc.set_field(radios[0].id, "true");
        let v = |i: usize| {
            doc.field(radios[i].id)
                .map(|f| pdf::field_value(&f))
                .unwrap_or_default()
        };
        t.check(
            "radio: first on",
            v(0) == "true" && v(1) == "false",
            format!("{} {}", v(0), v(1)),
        );
        let _ = doc.set_field(radios[1].id, "true");
        t.check(
            "radio: picking the second clears the first",
            v(0) == "false" && v(1) == "true",
            format!("{} {}", v(0), v(1)),
        );
    } else {
        t.check("two radio buttons", false, radios.len());
    }
    if let Some(u) = fields.iter().find(|x| x.name == "Unset") {
        t.check(
            "empty dropdown reads as empty",
            u.value.is_empty(),
            &u.value,
        );
        let _ = doc.set_field(u.id, "VA");
        let back = doc.set_field(u.id, "");
        t.check(
            "dropdown can go back to empty",
            back.is_ok(),
            format!("{back:?}"),
        );
    }
    if let Some(z) = fields.iter().find(|x| x.name == "Zip") {
        let _ = doc.set_field(z.id, "275221234");
        let v = doc
            .field(z.id)
            .map(|f| pdf::field_value(&f))
            .unwrap_or_default();
        t.check("length limit kept", v.chars().count() <= 5, v);
    }
    if let Some(o) = fields.iter().find(|x| x.name == "OverBox") {
        let odd = "Zoë Müller — ¿sí? 東京 🙂";
        let _ = doc.set_field(o.id, odd);
        let v = doc
            .field(o.id)
            .map(|f| pdf::field_value(&f))
            .unwrap_or_default();
        t.check("accents and other scripts accepted", v == odd, v);
    }

    if !pages::qpdf_available() {
        println!("SKIP  XFA, locked-file and page-tool checks: qpdf is not installed");
        return;
    }
    // IRS forms keep the form dictionary inside a compressed object stream.
    let packed = dir.join("packed.pdf");
    let _ = pages::tidy(&f, &packed, None, false);
    let hidden = std::fs::read(&packed).is_ok_and(|b| !b.windows(4).any(|w| w == b"/XFA"));
    t.check(
        "test form hides its XFA from a plain search",
        hidden,
        "visible",
    );
    match Pdf::open(&packed, None) {
        Ok(d) => {
            t.check("XFA spotted inside a compressed file", d.has_xfa, "missed");
            t.check("unsigned form isn't called signed", !d.is_signed, "signed");
            let id = d
                .fields()
                .iter()
                .find(|x| x.name == "OverBox")
                .map(|x| x.id);
            if let Some(id) = id {
                let _ = d.set_field(id, "Dennis Example");
            }
            let out = dir.join("packed-out.pdf");
            let s = d.save_copy(&out);
            t.check("form with XFA saves", s.is_ok(), format!("{s:?}"));
            if let Ok(re) = Pdf::open(&out, None) {
                t.check("saved copy drops the stale XFA", !re.has_xfa, "still there");
                let v = re
                    .fields()
                    .into_iter()
                    .find(|x| x.name == "OverBox")
                    .map(|x| x.value);
                t.check(
                    "and keeps what was typed",
                    v.as_deref() == Some("Dennis Example"),
                    format!("{v:?}"),
                );
                t.check(
                    "and keeps every field",
                    re.fields().len() == fields.len(),
                    re.fields().len(),
                );
            } else {
                t.check("saved copy reopens", false, "no");
            }
        }
        Err(e) => t.check("packed form opens", false, e),
    }

    // A locked PDF: filling keeps it locked, and page tools get the password.
    let locked = dir.join("locked.pdf");
    let made = pages::qpdf_cmd()
        .args(["--encrypt", "open sesame", "owner", "256", "--"])
        .arg(&f)
        .arg(&locked)
        .status()
        .is_ok_and(|s| s.success());
    t.check("make a locked test file", made, "qpdf refused");
    t.check(
        "locked file asks for its password",
        matches!(Pdf::open(&locked, None), Err(pdf::OpenError::NeedsPassword)),
        "",
    );
    t.check(
        "wrong password is refused",
        matches!(
            Pdf::open(&locked, Some("nope")),
            Err(pdf::OpenError::WrongPassword)
        ),
        "",
    );
    let pw = Some("open sesame".to_string());
    match Pdf::open(&locked, pw.as_deref()) {
        Ok(d) => {
            let id = d
                .fields()
                .iter()
                .find(|x| x.name == "OverBox")
                .map(|x| x.id);
            if let Some(id) = id {
                let _ = d.set_field(id, "Dennis Example");
            }
            let out = dir.join("locked-out.pdf");
            let s = d.save_copy(&out);
            t.check("locked form saves", s.is_ok(), format!("{s:?}"));
            t.check(
                "the copy is still locked",
                matches!(Pdf::open(&out, None), Err(pdf::OpenError::NeedsPassword)),
                "it opened without a password",
            );
            let v = Pdf::open(&out, pw.as_deref())
                .ok()
                .and_then(|r| r.fields().into_iter().find(|x| x.name == "OverBox"))
                .map(|x| x.value);
            t.check(
                "and holds what was typed",
                v.as_deref() == Some("Dennis Example"),
                format!("{v:?}"),
            );
        }
        Err(e) => t.check("locked file opens with its password", false, e),
    }
    let run = |out: &str| Run {
        input: locked.clone(),
        password: pw.clone(),
        n_pages: 1,
        output: dir.join(out),
    };
    let r = pages::run(
        &Job::Rotate {
            pages: vec![1],
            degrees: 90,
        },
        &run("lr.pdf"),
    );
    t.check("rotate a locked file", r.is_ok(), format!("{r:?}"));
    let r = pages::run(&Job::Pick { pages: vec![1, 1] }, &run("lp.pdf"));
    t.check("pick pages from a locked file", r.is_ok(), format!("{r:?}"));
    let r = pages::run(
        &Job::Merge {
            inputs: vec![f.clone(), locked.clone()],
        },
        &run("lm.pdf"),
    );
    let n = Pdf::open(&dir.join("lm.pdf"), None)
        .map(|d| d.n_pages())
        .unwrap_or(0);
    t.check(
        "merge a locked file with another",
        r.is_ok() && n == 2,
        format!("{r:?} pages={n}"),
    );

    // Awkward names
    let odd = dir.join("50%d off & \u{201c}lease\u{201d}.pdf");
    let _ = std::fs::write(&odd, crate::fixture::long_pdf(5));
    let r = pages::run(
        &Job::Split { every: 2 },
        &Run {
            input: odd.clone(),
            password: None,
            n_pages: 5,
            output: dir.join("odd split"),
        },
    );
    let all = r
        .as_ref()
        .is_ok_and(|v| v.len() == 3 && v.iter().all(|p| p.exists()));
    t.check("split a file with an awkward name", all, format!("{r:?}"));
    let long = dir.join(format!("{}.pdf", "a".repeat(245)));
    let _ = std::fs::write(&long, crate::fixture::sample_pdf());
    if let Ok(d) = Pdf::open(&long, None) {
        let s = d.save_copy(&dir.join(format!("{}.pdf", "b".repeat(250))));
        t.check("save under a very long name", s.is_ok(), format!("{s:?}"));
        let p = pdf::suggested_copy_path(&long, "filled");
        let len = p.file_name().map(|n| n.len()).unwrap_or(0);
        t.check("suggested name fits the 255-byte limit", len <= 255, len);
    }
}

/// What's saved must look like what was on screen. Checking that a mark is
/// *there* isn't enough: poppler 24.02 once saved signatures as a "Draft" stamp.
fn saved_looks_the_same(t: &mut T, dir: &std::path::Path) {
    let img = signature_image();
    for rotate in [0, 90] {
        for what in [
            "signature",
            "highlight",
            "typed text",
            "tick",
            "note",
            "everything",
        ] {
            let all = what == "everything";
            let f = dir.join(format!("look-{rotate}.pdf"));
            let o = crate::fixture::Tricky {
                rotate,
                crop: rotate != 0,
                xfa: false,
            };
            let _ = std::fs::write(&f, crate::fixture::tricky_pdf(o));
            let Ok(d) = Pdf::open(&f, None) else { continue };
            let blank = page_pixels(&d);
            let fields = d.fields();
            let id = |n: &str| {
                fields
                    .iter()
                    .find(|x| x.name == n)
                    .map(|x| x.id)
                    .unwrap_or(-1)
            };
            if all || what == "signature" {
                let r = pdf::PtRect {
                    x: 60.0,
                    y: 60.0,
                    w: 160.0,
                    h: 50.0,
                };
                let _ = d.add_signature_stamp(0, r, &img);
            }
            if all || what == "highlight" {
                for h in d.find(0, "TARGETWORD") {
                    d.add_highlight(0, &d.selection_boxes(0, pdf::Drag::over(h)));
                }
            }
            if all || what == "typed text" {
                let _ = d.set_field(id("Zip"), "27565");
                let _ = d.set_field(id("Unset"), "VA");
            }
            if all || what == "tick" {
                let _ = d.set_field(id("Pick"), "true");
            }
            if all || what == "note" {
                d.add_note(0, 300.0, 60.0, "note");
            }
            let screen = page_pixels(&d);
            let out = dir.join("look-out.pdf");
            let saved = d.save_copy(&out);
            let after = Pdf::open(&out, None)
                .map(|x| page_pixels(&x))
                .unwrap_or_default();
            let name = format!("rotate {rotate}: saved {what} looks as it did on screen");
            // "tick" draws nothing recognisable in the test form
            t.check(
                &format!("rotate {rotate}: {what} shows up"),
                what == "tick" || differ(&blank, &screen) > 20,
                "nothing drawn",
            );
            let n = differ(&screen, &after);
            t.check(
                &name,
                saved.is_ok() && n < 20,
                format!("{saved:?}, {n} pixels differ"),
            );
        }
    }
}

fn page_pixels(d: &Pdf) -> Vec<u8> {
    d.render(0, 1.0, false)
        .and_then(|mut s| s.data().ok().map(|x| x.to_vec()))
        .unwrap_or_default()
}

fn differ(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return usize::MAX;
    }
    a.chunks(4)
        .zip(b.chunks(4))
        .filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 40))
        .count()
}

fn long_documents(t: &mut T, dir: &std::path::Path) {
    let f = dir.join("long.pdf");
    let _ = std::fs::write(&f, crate::fixture::long_pdf(2000));
    let started = std::time::Instant::now();
    let Ok(d) = Pdf::open(&f, None) else {
        return t.check("2,000 pages open", false, "no");
    };
    let ms = started.elapsed().as_millis();
    t.check(
        "2,000 pages open in under 3 s",
        d.n_pages() == 2000 && ms < 3000,
        format!("{ms} ms"),
    );
    t.check(
        "mixed page sizes",
        d.size(0) == (612.0, 792.0) && d.size(1) == (792.0, 612.0),
        "",
    );
    t.check(
        "find on the last page",
        d.find(1999, "footer2000").len() == 1,
        "no",
    );
    let big = d.render(0, 40.0, false);
    let fits = big.is_some_and(|s| s.width() as i64 * s.height() as i64 <= 41_000_000);
    t.check("extreme zoom stays within memory", fits, "too big or blank");
}

fn marks(t: &mut T, dir: &std::path::Path, sample: &std::path::Path) {
    let Ok(d) = Pdf::open(sample, None) else {
        return;
    };
    // Drag from the end of one line back to the start of a lower one.
    let up = d.find(0, "Full name:");
    let low = d.find(0, "State:");
    if let (Some(a), Some(b)) = (up.first(), low.first()) {
        let text = d.text_between(
            0,
            pdf::Drag {
                from: (a.x + a.w + 5.0, a.y + a.h / 2.0),
                to: (b.x - 2.0, b.y + b.h / 2.0),
            },
        );
        t.check(
            "right-to-left drag reads like a drag",
            text.contains("I agree") && !text.contains("Full") && !text.contains("State"),
            format!("{text:?}"),
        );
    }
    let img = signature_image();
    let area = pdf::PtRect {
        x: 560.0,
        y: 770.0,
        w: 150.0,
        h: 60.0,
    };
    let r = area.fit(320.0, 100.0, d.size(0));
    t.check(
        "signature near a corner stays on the page",
        r.x >= 0.0 && r.x + r.w <= 612.01 && r.y + r.h <= 792.01 && (r.w / r.h - 3.2).abs() < 0.01,
        format!("{r:?}"),
    );
    if let Ok(a) = d.add_signature_stamp(0, r, &img) {
        t.check("stamp is noticed", d.has_stamp_in(0, r), "no");
        d.remove_annot(0, &a);
        let out = dir.join("undone.pdf");
        let _ = d.save_copy(&out);
        let gone = Pdf::open(&out, None).is_ok_and(|x| !x.has_stamp_in(0, r));
        t.check(
            "undone signature isn't in the saved copy",
            gone,
            "still there",
        );
    }
}
