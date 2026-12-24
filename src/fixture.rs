// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! A tiny two-page PDF with a text field, a checkbox, a dropdown and an
//! outline, written by hand so `--selftest` and the unit tests need no files
//! and no network.

pub fn sample_pdf() -> Vec<u8> {
    let p1 = "BT /F1 24 Tf 72 700 Td (Phosphor Read selftest) Tj ET\n\
              BT /F1 12 Tf 72 656 Td (Full name:) Tj ET\n\
              BT /F1 12 Tf 72 626 Td (I agree:) Tj ET\n\
              BT /F1 12 Tf 72 596 Td (State:) Tj ET\n\
              BT /F1 12 Tf 72 540 Td (The quick brown fox jumps over the lazy dog.) Tj ET";
    let p2 = "BT /F1 18 Tf 72 700 Td (Second page: apple orchard lease terms) Tj ET";
    let yes = "0 g 2 2 12 12 re f";
    let off = "";
    let objs: Vec<String> = vec![
        // 1 catalog
        "<< /Type /Catalog /Pages 2 0 R /Outlines 9 0 R /PageMode /UseOutlines \
         /AcroForm << /Fields [5 0 R 6 0 R 15 0 R] /DA (/Helv 0 Tf 0 g) \
         /DR << /Font << /Helv 7 0 R >> >> >> >>"
            .into(),
        // 2 pages
        "<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>".into(),
        // 3 page 1
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 7 0 R >> >> /Annots [5 0 R 6 0 R 15 0 R] >>"
            .into(),
        // 4 page 1 content
        stream(p1),
        // 5 text field
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (FullName) /TU (Full name) \
         /Rect [150 650 420 672] /P 3 0 R /DA (/Helv 12 Tf 0 g) /F 4 /V () \
         /MK << /BC [0 0 0] >> >>"
            .into(),
        // 6 checkbox
        "<< /Type /Annot /Subtype /Widget /FT /Btn /T (Agree) /TU (I agree) \
         /Rect [150 622 166 638] /P 3 0 R /F 4 /V /Off /AS /Off \
         /AP << /N << /Yes 10 0 R /Off 11 0 R >> >> /MK << /BC [0 0 0] >> >>"
            .into(),
        // 7 font
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        // 8 page 2
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 12 0 R \
         /Resources << /Font << /F1 7 0 R >> >> >>"
            .into(),
        // 9 outlines
        "<< /Type /Outlines /First 13 0 R /Last 14 0 R /Count 2 >>".into(),
        // 10 checkbox on appearance
        xobject(yes),
        // 11 checkbox off appearance
        xobject(off),
        // 12 page 2 content
        stream(p2),
        // 13, 14 outline items
        "<< /Title (Introduction) /Parent 9 0 R /Next 14 0 R /Dest [3 0 R /XYZ 0 792 0] >>".into(),
        "<< /Title (Lease terms) /Parent 9 0 R /Prev 13 0 R /Dest [8 0 R /Fit] >>".into(),
        // 15 choice
        "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /T (State) /TU (State) \
         /Opt [(NC) (VA) (SC)] /V (NC) /Rect [150 590 260 610] /P 3 0 R \
         /DA (/Helv 12 Tf 0 g) /F 4 >>"
            .into(),
    ];
    assemble(&objs, "/Info << /Title (Phosphor Read sample) >>")
}

fn assemble(objs: &[String], trailer_extra: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R {trailer_extra} >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn stream(s: &str) -> String {
    format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len() + 1)
}

fn xobject(s: &str) -> String {
    format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 16 16] /Length {} >>\nstream\n{s}\nendstream",
        s.len() + 1
    )
}

/// Write the sample to a private temp folder; returns (dir, file).
pub fn write_sample() -> std::io::Result<(std::path::PathBuf, std::path::PathBuf)> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = std::env::temp_dir().join(format!(
        "phosphor-read-selftest-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&dir)?;
    let f = dir.join("sample.pdf");
    std::fs::write(&f, sample_pdf())?;
    Ok((dir, f))
}

/// Knobs for `tricky_pdf`: the page shapes and form features real paperwork has.
#[derive(Clone, Copy, Default)]
pub struct Tricky {
    pub rotate: i32,
    /// Crop the page so its visible origin isn't (0, 0).
    pub crop: bool,
    /// Add an /XFA entry beside the normal fields (as IRS forms do).
    pub xfa: bool,
}

/// One page with a word and a red box at known places, plus the field types
/// that go wrong most easily: a radio pair, a dropdown with nothing chosen, a
/// text field with a length limit and a signature field.
pub fn tricky_pdf(o: Tricky) -> Vec<u8> {
    let content = "1 0 0 rg 200 400 120 24 re f 0 g\nBT /F1 20 Tf 200 500 Td (TARGETWORD) Tj ET";
    let crop = if o.crop {
        "/CropBox [50 60 562 732]"
    } else {
        ""
    };
    let xfa = if o.xfa { "/XFA 13 0 R" } else { "" };
    let objs: Vec<String> = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R 9 0 R 10 0 R 12 0 R] \
             {xfa} /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 7 0 R >> >> >> >>"
        ),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {crop} /Rotate {} /Contents 4 0 R \
             /Resources << /Font << /F1 7 0 R >> >> /Annots [5 0 R 8 0 R 11 0 R 9 0 R 10 0 R 12 0 R] >>",
            o.rotate
        ),
        stream(content),
        // 5: text field exactly over the red box
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (OverBox) /Rect [200 400 320 424] /P 3 0 R \
         /DA (/Helv 12 Tf 0 g) /F 4 /V () >>"
            .into(),
        // 6: radio group with kids 8 and 11
        "<< /FT /Btn /Ff 49152 /T (Pick) /V /Off /Kids [8 0 R 11 0 R] >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        radio_kid("One", 200),
        // 9: dropdown with no choice made
        "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /T (Unset) /Opt [(NC) (VA)] \
         /Rect [200 300 300 320] /P 3 0 R /DA (/Helv 12 Tf 0 g) /F 4 >>"
            .into(),
        // 10: 5 characters at most
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Zip) /TU (ZIP code) /MaxLen 5 \
         /Rect [200 260 300 280] /P 3 0 R /DA (/Helv 12 Tf 0 g) /F 4 /V () >>"
            .into(),
        radio_kid("Two", 240),
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (SignHere) /Rect [200 180 400 220] /P 3 0 R /F 4 >>"
            .into(),
        "[(template) 14 0 R]".into(),
        stream("<template xmlns=\"http://www.xfa.org/schema/xfa-template/3.0/\"/>"),
    ];
    assemble(&objs, "")
}

fn radio_kid(on: &str, x: i32) -> String {
    format!(
        "<< /Type /Annot /Subtype /Widget /Parent 6 0 R /Rect [{x} 340 {} 356] /P 3 0 R /F 4 \
         /AS /Off /AP << /N << /{on} 4 0 R /Off 14 0 R >> >> >>",
        x + 16
    )
}

/// Many plain pages, alternating portrait and landscape.
pub fn long_pdf(n: usize) -> Vec<u8> {
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    for i in 0..n {
        let mb = if i % 2 == 0 {
            "0 0 612 792"
        } else {
            "0 0 792 612"
        };
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{mb}] /Contents {} 0 R \
             /Resources << /Font << /F1 3 0 R >> >> >>",
            5 + i * 2
        ));
        objs.push(stream(&format!(
            "BT /F1 40 Tf 72 500 Td (Page number {}) Tj ET BT /F1 14 Tf 72 40 Td (footer{}) Tj ET",
            i + 1,
            i + 1
        )));
    }
    assemble(&objs, "")
}
