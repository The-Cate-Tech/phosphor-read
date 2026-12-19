// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The document model: a thin, testable layer over poppler-glib.
//!
//! Coordinate rule used everywhere in this file:
//! * "page points, top-left" (`PtRect`) is what the UI works in: origin at the
//!   top-left corner of the page, y grows downwards, 1 unit = 1 PDF point.
//! * poppler's find results, form-field areas and annotation rectangles are in
//!   PDF space (origin bottom-left, y up). They are converted at this boundary
//!   and nowhere else.

use std::path::{Path, PathBuf};

use glib::translate::{FromGlibPtrFull, ToGlibPtr, ToGlibPtrMut, from_glib_none};
use poppler::prelude::*;

use poppler as pp;
pub use poppler::{Document, FormField, Page};

/// A rectangle in page points, origin top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PtRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl PtRect {
    pub fn from_corners(x1: f64, y1: f64, x2: f64, y2: f64) -> PtRect {
        PtRect {
            x: x1.min(x2),
            y: y1.min(y2),
            w: (x2 - x1).abs(),
            h: (y2 - y1).abs(),
        }
    }

    /// From a poppler rectangle in PDF space (bottom-left origin).
    fn from_pdf(r: &pp::Rectangle, page_h: f64) -> PtRect {
        PtRect::from_corners(r.x1(), page_h - r.y1(), r.x2(), page_h - r.y2())
    }

    /// To a poppler rectangle in PDF space.
    fn to_pdf(self, page_h: f64) -> pp::Rectangle {
        let mut r = pp::Rectangle::new();
        r.set_x1(self.x);
        r.set_x2(self.x + self.w);
        r.set_y1(page_h - (self.y + self.h));
        r.set_y2(page_h - self.y);
        r
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text { multiline: bool, password: bool },
    Check,
    Radio,
    Button,
    Choice { combo: bool, editable: bool },
    Signature,
    Unknown,
}

/// A form field as the UI sees it.
#[derive(Clone, Debug)]
pub struct FieldInfo {
    pub id: i32,
    pub page: i32,
    pub rect: PtRect,
    pub name: String,
    /// The human label (/TU) when the form provides one, else the name.
    pub label: String,
    pub kind: FieldKind,
    pub value: String,
    pub read_only: bool,
    pub items: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct OutlineEntry {
    pub depth: usize,
    pub title: String,
    /// 0-based page, when the entry points into this document.
    pub page: Option<i32>,
}

pub struct Pdf {
    pub doc: Document,
    pub path: PathBuf,
    pub password: Option<String>,
    sizes: Vec<(f64, f64)>,
    pub has_xfa: bool,
}

#[derive(Debug)]
pub enum OpenError {
    NeedsPassword,
    WrongPassword,
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            OpenError::NeedsPassword => write!(f, "This PDF is locked with a password."),
            OpenError::WrongPassword => write!(f, "That password didn't unlock the PDF."),
            OpenError::Other(s) => write!(f, "{s}"),
        }
    }
}

impl Pdf {
    pub fn open(path: &Path, password: Option<&str>) -> Result<Pdf, OpenError> {
        let path = path
            .canonicalize()
            .map_err(|e| OpenError::Other(format!("Can't open {}: {e}", path.display())))?;
        let uri =
            glib::filename_to_uri(&path, None).map_err(|e| OpenError::Other(e.to_string()))?;
        let doc = Document::from_file(&uri, password).map_err(|e| {
            if e.matches(pp::Error::Encrypted) {
                if password.is_some() {
                    OpenError::WrongPassword
                } else {
                    OpenError::NeedsPassword
                }
            } else {
                OpenError::Other(format!(
                    "This file couldn't be read as a PDF: {}",
                    e.message()
                ))
            }
        })?;
        let n = doc.n_pages();
        let sizes = (0..n)
            .map(|i| doc.page(i).map(|p| p.size()).unwrap_or((612.0, 792.0)))
            .collect();
        let has_xfa = file_mentions_xfa(&path);
        Ok(Pdf {
            doc,
            path,
            password: password.map(str::to_owned),
            sizes,
            has_xfa,
        })
    }

    pub fn n_pages(&self) -> i32 {
        self.sizes.len() as i32
    }

    pub fn size(&self, page: i32) -> (f64, f64) {
        self.sizes
            .get(page as usize)
            .copied()
            .unwrap_or((612.0, 792.0))
    }

    pub fn max_width(&self) -> f64 {
        self.sizes.iter().map(|s| s.0).fold(1.0, f64::max)
    }

    pub fn page(&self, page: i32) -> Option<Page> {
        self.doc.page(page)
    }

    pub fn title(&self) -> String {
        self.doc
            .title()
            .map(|t| t.to_string())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| {
                self.path
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
    }

    /// Render a page at `scale` (device pixels per point). Night mode remaps
    /// lightness after rendering; the document itself is never changed.
    pub fn render(&self, page: i32, scale: f64, night: bool) -> Option<cairo::ImageSurface> {
        let p = self.page(page)?;
        let (w, h) = self.size(page);
        let pw = (w * scale).ceil().max(1.0) as i32;
        let ph = (h * scale).ceil().max(1.0) as i32;
        let mut surf = cairo::ImageSurface::create(cairo::Format::ARgb32, pw, ph).ok()?;
        {
            let cr = cairo::Context::new(&surf).ok()?;
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.paint().ok()?;
            cr.scale(scale, scale);
            p.render(&cr);
        }
        if night {
            surf.flush();
            if let Ok(mut data) = surf.data() {
                night_remap(&mut data);
            }
        }
        Some(surf)
    }

    /// 0-based page indices with at least one hit, and the hit rectangles.
    pub fn find(&self, page: i32, needle: &str) -> Vec<PtRect> {
        if needle.trim().is_empty() {
            return Vec::new();
        }
        let Some(p) = self.page(page) else {
            return Vec::new();
        };
        let (_, h) = self.size(page);
        p.find_text_with_options(needle, pp::FindFlags::DEFAULT)
            .iter()
            .map(|r| PtRect::from_pdf(r, h))
            .collect()
    }

    pub fn page_text(&self, page: i32) -> String {
        self.page(page)
            .and_then(|p| p.text())
            .map(|t| t.to_string())
            .unwrap_or_default()
    }

    /// Text inside a top-left rectangle.
    pub fn text_in(&self, page: i32, r: PtRect) -> String {
        let Some(p) = self.page(page) else {
            return String::new();
        };
        let mut rect = pp::Rectangle::new();
        rect.set_x1(r.x);
        rect.set_y1(r.y);
        rect.set_x2(r.x + r.w);
        rect.set_y2(r.y + r.h);
        p.selected_text(pp::SelectionStyle::Glyph, &mut rect)
            .map(|t| t.to_string())
            .unwrap_or_default()
    }

    /// Glyph boxes covered by a top-left selection rectangle (in points).
    pub fn selection_boxes(&self, page: i32, r: PtRect) -> Vec<PtRect> {
        let Some(p) = self.page(page) else {
            return Vec::new();
        };
        let mut rect = pp::Rectangle::new();
        rect.set_x1(r.x);
        rect.set_y1(r.y);
        rect.set_x2(r.x + r.w);
        rect.set_y2(r.y + r.h);
        let Some(region) = p.selected_region(1.0, pp::SelectionStyle::Glyph, &mut rect) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for i in 0..region.num_rectangles() {
            let rr = region.rectangle(i);
            out.push(PtRect {
                x: rr.x() as f64,
                y: rr.y() as f64,
                w: rr.width() as f64,
                h: rr.height() as f64,
            });
        }
        merge_line_boxes(out)
    }

    pub fn outline(&self) -> Vec<OutlineEntry> {
        let mut out = Vec::new();
        unsafe {
            let raw = poppler_sys::poppler_index_iter_new(self.doc.to_glib_none().0);
            if !raw.is_null() {
                let mut it: pp::IndexIter = glib::translate::from_glib_full(raw);
                self.walk_outline(&mut it, 0, &mut out);
            }
        }
        out
    }

    fn walk_outline(&self, it: &mut pp::IndexIter, depth: usize, out: &mut Vec<OutlineEntry>) {
        loop {
            let (title, page) = index_action(&self.doc, it);
            if let Some(title) = title {
                out.push(OutlineEntry { depth, title, page });
            }
            if let Some(mut child) = it.child()
                && depth < 12
            {
                self.walk_outline(&mut child, depth + 1, out);
            }
            if !it.next() {
                break;
            }
        }
    }

    pub fn fields(&self) -> Vec<FieldInfo> {
        let mut out = Vec::new();
        for page in 0..self.n_pages() {
            out.extend(self.page_fields(page));
        }
        out
    }

    pub fn page_fields(&self, page: i32) -> Vec<FieldInfo> {
        let Some(p) = self.page(page) else {
            return Vec::new();
        };
        let (_, h) = self.size(page);
        let mut out = Vec::new();
        for m in p.form_field_mapping() {
            // poppler-rs doesn't expose the mapping's fields; read the C struct.
            let (f, area): (FormField, pp::Rectangle) = unsafe {
                let raw: *const poppler_sys::PopplerFormFieldMapping = m.to_glib_none().0;
                if (*raw).field.is_null() {
                    continue;
                }
                (
                    from_glib_none((*raw).field),
                    from_glib_none(&(*raw).area as *const poppler_sys::PopplerRectangle),
                )
            };
            out.push(field_info(&f, page, PtRect::from_pdf(&area, h)));
        }
        out
    }

    pub fn field(&self, id: i32) -> Option<FormField> {
        self.doc.form_field(id)
    }

    /// Set a field from text. Checkboxes take "true"/"false" (or yes/no/on/off),
    /// choices take the item text. Returns the old value.
    pub fn set_field(&self, id: i32, value: &str) -> Result<String, String> {
        let f = self.field(id).ok_or("No such field")?;
        if f.is_read_only() {
            return Err("That field is read-only.".into());
        }
        let old = field_value(&f);
        match f.field_type() {
            pp::FormFieldType::Text => f.text_set_text(value),
            pp::FormFieldType::Button => {
                let on = matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "true" | "yes" | "on" | "1" | "x" | "checked"
                );
                f.button_set_state(on);
            }
            pp::FormFieldType::Choice => {
                let n = f.choice_get_n_items();
                let idx = (0..n).find(|i| {
                    f.choice_get_item(*i)
                        .map(|s| s.as_str() == value)
                        .unwrap_or(false)
                });
                match idx {
                    Some(i) => {
                        f.choice_unselect_all();
                        f.choice_select_item(i);
                    }
                    None if f.choice_is_editable() => f.choice_set_text(value),
                    None => return Err(format!("\"{value}\" isn't one of this list's choices.")),
                }
            }
            _ => return Err("This kind of field can't be filled here.".into()),
        }
        Ok(old)
    }

    /// Add a highlight covering top-left boxes. Returns the annotation.
    pub fn add_highlight(&self, page: i32, boxes: &[PtRect]) -> Option<pp::Annot> {
        if boxes.is_empty() {
            return None;
        }
        let p = self.page(page)?;
        let (_, h) = self.size(page);
        let bounds = union(boxes);
        let mut rect = bounds.to_pdf(h);
        unsafe {
            let arr = glib::ffi::g_array_sized_new(
                0,
                0,
                std::mem::size_of::<poppler_sys::PopplerQuadrilateral>() as u32,
                boxes.len() as u32,
            );
            for b in boxes {
                let (x1, x2) = (b.x, b.x + b.w);
                let (ytop, ybot) = (h - b.y, h - (b.y + b.h));
                let q = poppler_sys::PopplerQuadrilateral {
                    p1: poppler_sys::PopplerPoint { x: x1, y: ytop },
                    p2: poppler_sys::PopplerPoint { x: x2, y: ytop },
                    p3: poppler_sys::PopplerPoint { x: x1, y: ybot },
                    p4: poppler_sys::PopplerPoint { x: x2, y: ybot },
                };
                glib::ffi::g_array_append_vals(arr, &q as *const _ as *const _, 1);
            }
            let raw = poppler_sys::poppler_annot_text_markup_new_highlight(
                self.doc.to_glib_none().0,
                rect.to_glib_none_mut().0,
                arr,
            );
            glib::ffi::g_array_unref(arr);
            if raw.is_null() {
                return None;
            }
            let annot = pp::Annot::from_glib_full(raw);
            let mut c = pp::Color::new();
            // Phosphor green, softened: real highlighter on paper, readable in Night page.
            c.set_red(0x4a * 257);
            c.set_green(0xde * 257);
            c.set_blue(0x80 * 257);
            annot.set_color(Some(&c));
            p.add_annot(&annot);
            Some(annot)
        }
    }

    /// A sticky note at a top-left point.
    pub fn add_note(&self, page: i32, x: f64, y: f64, text: &str) -> Option<pp::Annot> {
        let p = self.page(page)?;
        let (_, h) = self.size(page);
        let mut rect = PtRect {
            x,
            y,
            w: 20.0,
            h: 20.0,
        }
        .to_pdf(h);
        unsafe {
            let raw = poppler_sys::poppler_annot_text_new(
                self.doc.to_glib_none().0,
                rect.to_glib_none_mut().0,
            );
            if raw.is_null() {
                return None;
            }
            let annot = pp::Annot::from_glib_full(raw);
            annot.set_contents(text);
            let mut c = pp::Color::new();
            c.set_red(0xf2 * 257);
            c.set_green(0xb2 * 257);
            c.set_blue(0x5c * 257);
            annot.set_color(Some(&c));
            p.add_annot(&annot);
            Some(annot)
        }
    }

    /// Place a drawn signature image as a stamp annotation.
    pub fn add_signature_stamp(
        &self,
        page: i32,
        r: PtRect,
        image: &cairo::ImageSurface,
    ) -> Result<pp::Annot, String> {
        let p = self.page(page).ok_or("No such page")?;
        let (_, h) = self.size(page);
        let mut rect = r.to_pdf(h);
        unsafe {
            let raw = poppler_sys::poppler_annot_stamp_new(
                self.doc.to_glib_none().0,
                rect.to_glib_none_mut().0,
            );
            if raw.is_null() {
                return Err("Poppler couldn't create a stamp.".into());
            }
            let annot = pp::Annot::from_glib_full(raw);
            let mut err = std::ptr::null_mut();
            let ok = poppler_sys::poppler_annot_stamp_set_custom_image(
                raw as *mut poppler_sys::PopplerAnnotStamp,
                image.to_raw_none(),
                &mut err,
            );
            if ok == 0 {
                let e = glib::Error::from_glib_full(err);
                return Err(format!(
                    "The signature image couldn't be attached: {}",
                    e.message()
                ));
            }
            annot.set_contents("Signature (drawn stamp)");
            p.add_annot(&annot);
            Ok(annot)
        }
    }

    pub fn remove_annot(&self, page: i32, annot: &pp::Annot) {
        if let Some(p) = self.page(page) {
            p.remove_annot(annot);
        }
    }

    /// Notes on a page (for showing their text on hover / click).
    pub fn notes(&self, page: i32) -> Vec<(PtRect, String)> {
        let Some(p) = self.page(page) else {
            return Vec::new();
        };
        let (_, h) = self.size(page);
        p.annot_mapping()
            .into_iter()
            .filter_map(|m| {
                let (a, area): (pp::Annot, pp::Rectangle) = unsafe {
                    let raw: *const poppler_sys::PopplerAnnotMapping = m.to_glib_none().0;
                    if (*raw).annot.is_null() {
                        return None;
                    }
                    (
                        from_glib_none((*raw).annot),
                        from_glib_none(&(*raw).area as *const poppler_sys::PopplerRectangle),
                    )
                };
                if a.annot_type() != pp::AnnotType::Text {
                    return None;
                }
                let text = a.contents().map(|c| c.to_string()).unwrap_or_default();
                Some((PtRect::from_pdf(&area, h), text))
            })
            .collect()
    }

    /// Save a copy. Refuses to write over the opened file (the fence).
    ///
    /// Poppler writes stamp images (drawn signatures) uncompressed, which can
    /// make a one-page form several hundred KB. When qpdf is installed the copy
    /// is passed through it once (lossless Flate + object streams).
    pub fn save_copy(&self, dest: &Path) -> Result<(), String> {
        guard_not_original(&self.path, dest)?;
        let tmp = dest.with_file_name(format!(
            ".{}.phosphor-read-{}.tmp",
            dest.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            std::process::id()
        ));
        let uri = glib::filename_to_uri(&tmp, None).map_err(|e| e.to_string())?;
        self.doc
            .save(&uri)
            .map_err(|e| format!("Couldn't save: {}", e.message()))?;
        set_private_mode_if_new(&tmp);
        let compacted = crate::pages::qpdf_available()
            && crate::pages::qpdf_cmd()
                .arg("--no-warn")
                .arg(&tmp)
                .arg(dest)
                .arg("--object-streams=generate")
                .arg("--compress-streams=y")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| matches!(s.code(), Some(0) | Some(3)))
                .unwrap_or(false);
        if compacted {
            let _ = std::fs::remove_file(&tmp);
        } else {
            std::fs::rename(&tmp, dest).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                format!("Couldn't save: {e}")
            })?;
        }
        set_private_mode_if_new(dest);
        Ok(())
    }
}

/// Saved copies of personal forms are private by default (0600), matching how
/// a filled tax or lease form should sit on a shared machine.
fn set_private_mode_if_new(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
}

/// The fence: an output path may never be the file the user opened (after
/// resolving symlinks), nor any other input.
pub fn guard_not_original(original: &Path, dest: &Path) -> Result<(), String> {
    let o = original
        .canonicalize()
        .unwrap_or_else(|_| original.to_path_buf());
    let d = match dest.canonicalize() {
        Ok(d) => d,
        // Doesn't exist yet: resolve the parent and re-attach the name.
        Err(_) => match (dest.parent(), dest.file_name()) {
            (Some(par), Some(name)) => par
                .canonicalize()
                .unwrap_or_else(|_| par.to_path_buf())
                .join(name),
            _ => dest.to_path_buf(),
        },
    };
    if o == d {
        Err("Phosphor Read never writes over the file you opened. Pick a new name; you can replace the original yourself afterwards if you want to.".into())
    } else {
        Ok(())
    }
}

/// "<name> (filled).pdf" next to the original, numbered if that's taken.
pub fn suggested_copy_path(original: &Path, tag: &str) -> PathBuf {
    let dir = original.parent().unwrap_or(Path::new("."));
    let stem = original
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "document".into());
    let first = dir.join(format!("{stem} ({tag}).pdf"));
    if !first.exists() {
        return first;
    }
    for n in 2..1000 {
        let p = dir.join(format!("{stem} ({tag} {n}).pdf"));
        if !p.exists() {
            return p;
        }
    }
    first
}

fn field_info(f: &FormField, page: i32, rect: PtRect) -> FieldInfo {
    let name = f
        .partial_name()
        .or_else(|| f.name())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let label = f
        .alternate_ui_name()
        .map(|s| s.to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| name.clone());
    let kind = match f.field_type() {
        pp::FormFieldType::Text => FieldKind::Text {
            multiline: f.text_get_text_type() == pp::FormTextType::Multiline,
            password: f.text_is_password(),
        },
        pp::FormFieldType::Button => match f.button_get_button_type() {
            pp::FormButtonType::Check => FieldKind::Check,
            pp::FormButtonType::Radio => FieldKind::Radio,
            _ => FieldKind::Button,
        },
        pp::FormFieldType::Choice => FieldKind::Choice {
            combo: f.choice_get_choice_type() == pp::FormChoiceType::Combo,
            editable: f.choice_is_editable(),
        },
        pp::FormFieldType::Signature => FieldKind::Signature,
        _ => FieldKind::Unknown,
    };
    let items = if matches!(kind, FieldKind::Choice { .. }) {
        (0..f.choice_get_n_items())
            .filter_map(|i| f.choice_get_item(i).map(|s| s.to_string()))
            .collect()
    } else {
        Vec::new()
    };
    FieldInfo {
        id: f.id(),
        page,
        rect,
        name,
        label,
        value: field_value(f),
        read_only: f.is_read_only(),
        kind,
        items,
    }
}

pub fn field_value(f: &FormField) -> String {
    match f.field_type() {
        pp::FormFieldType::Text => f.text_get_text().map(|s| s.to_string()).unwrap_or_default(),
        pp::FormFieldType::Button => {
            if f.button_get_state() {
                "true".into()
            } else {
                "false".into()
            }
        }
        pp::FormFieldType::Choice => {
            let n = f.choice_get_n_items();
            (0..n)
                .find(|i| f.choice_is_item_selected(*i))
                .and_then(|i| f.choice_get_item(i))
                .map(|s| s.to_string())
                .or_else(|| f.choice_get_text().map(|s| s.to_string()))
                .unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// Title and target page of an outline entry.
fn index_action(doc: &Document, it: &mut pp::IndexIter) -> (Option<String>, Option<i32>) {
    // SAFETY: the action comes from poppler for a live iterator; it's read
    // according to its type tag and freed exactly once.
    unsafe {
        let act = poppler_sys::poppler_index_iter_get_action(it.to_glib_none_mut().0);
        if act.is_null() {
            return (None, None);
        }
        let ty = (*act).type_;
        let mut title = None;
        let mut page = None;
        if ty == poppler_sys::POPPLER_ACTION_GOTO_DEST {
            let g = (*act).goto_dest;
            if !g.title.is_null() {
                title = Some(
                    std::ffi::CStr::from_ptr(g.title)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            if !g.dest.is_null() {
                let d = &*g.dest;
                if d.type_ == poppler_sys::POPPLER_DEST_NAMED && !d.named_dest.is_null() {
                    let name = std::ffi::CStr::from_ptr(d.named_dest)
                        .to_string_lossy()
                        .into_owned();
                    let cname = std::ffi::CString::new(name).unwrap_or_default();
                    let found = poppler_sys::poppler_document_find_dest(
                        doc.to_glib_none().0,
                        cname.as_ptr(),
                    );
                    if !found.is_null() {
                        if (*found).page_num > 0 {
                            page = Some((*found).page_num - 1);
                        }
                        poppler_sys::poppler_dest_free(found);
                    }
                } else if d.page_num > 0 {
                    page = Some(d.page_num - 1);
                }
            }
        } else {
            let a = (*act).any;
            if !a.title.is_null() {
                title = Some(
                    std::ffi::CStr::from_ptr(a.title)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        poppler_sys::poppler_action_free(act);
        (title, page)
    }
}

fn union(boxes: &[PtRect]) -> PtRect {
    let x1 = boxes.iter().map(|b| b.x).fold(f64::MAX, f64::min);
    let y1 = boxes.iter().map(|b| b.y).fold(f64::MAX, f64::min);
    let x2 = boxes.iter().map(|b| b.x + b.w).fold(f64::MIN, f64::max);
    let y2 = boxes.iter().map(|b| b.y + b.h).fold(f64::MIN, f64::max);
    PtRect::from_corners(x1, y1, x2, y2)
}

/// Glyph boxes on the same line become one box per line (cleaner highlights,
/// fewer quadrilaterals in the file).
pub fn merge_line_boxes(mut boxes: Vec<PtRect>) -> Vec<PtRect> {
    boxes.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut out: Vec<PtRect> = Vec::new();
    for b in boxes {
        if let Some(last) = out.last_mut() {
            let same_line = (last.y - b.y).abs() < last.h.min(b.h) * 0.5;
            let near = b.x <= last.x + last.w + b.h;
            if same_line && near {
                *last = union(&[*last, b]);
                continue;
            }
        }
        out.push(b);
    }
    out
}

/// XFA forms: poppler can't fill them. A cheap marker scan is enough to warn
/// honestly instead of failing silently.
pub fn file_mentions_xfa(path: &Path) -> bool {
    match std::fs::read(path) {
        Ok(b) => b.windows(4).any(|w| w == b"/XFA"),
        Err(_) => false,
    }
}

/// Night page: invert lightness, keep hue, then land on the suite's dark page
/// and light text tokens instead of pure black and white.
/// Pixels are premultiplied BGRA (cairo ARGB32, little-endian), and the page
/// is fully opaque because we paint white first.
pub fn night_remap(data: &mut [u8]) {
    // Page (#111318) and text (#e3e6ec).
    const BG: [f32; 3] = [0x11 as f32, 0x13 as f32, 0x18 as f32];
    const FG: [f32; 3] = [0xe3 as f32, 0xe6 as f32, 0xec as f32];
    let mut lut = [[0u8; 256]; 3];
    for (c, row) in lut.iter_mut().enumerate() {
        for (v, out) in row.iter_mut().enumerate() {
            let t = v as f32 / 255.0;
            *out = (BG[c] + (FG[c] - BG[c]) * t).round() as u8;
        }
    }
    for px in data.chunks_exact_mut(4) {
        let (b, g, r) = (px[0] as i32, px[1] as i32, px[2] as i32);
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        let shift = 255 - (mx + mn);
        let nr = (r + shift).clamp(0, 255) as usize;
        let ng = (g + shift).clamp(0, 255) as usize;
        let nb = (b + shift).clamp(0, 255) as usize;
        px[2] = lut[0][nr];
        px[1] = lut[1][ng];
        px[0] = lut[2][nb];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_maps_white_to_dark_page_and_black_to_light_text() {
        let mut px = [255u8, 255, 255, 255, 0, 0, 0, 255];
        night_remap(&mut px);
        assert_eq!(&px[0..3], &[0x18, 0x13, 0x11]);
        assert_eq!(&px[4..7], &[0xec, 0xe6, 0xe3]);
    }

    #[test]
    fn night_keeps_hue_of_saturated_colours() {
        // pure red stays red-ish (brightest channel is red)
        let mut px = [0u8, 0, 255, 255];
        night_remap(&mut px);
        assert!(px[2] > px[1] && px[2] > px[0]);
    }

    #[test]
    fn copy_name_is_tagged() {
        let p = suggested_copy_path(Path::new("/nonexistent/dir/Lease.pdf"), "filled");
        assert_eq!(p, Path::new("/nonexistent/dir/Lease (filled).pdf"));
    }

    #[test]
    fn fence_refuses_the_original_even_through_a_symlink() {
        let d = std::env::temp_dir().join(format!("pr-fence-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let orig = d.join("a.pdf");
        std::fs::write(&orig, b"x").unwrap();
        let link = d.join("link.pdf");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&orig, &link).unwrap();
        assert!(guard_not_original(&orig, &orig).is_err());
        assert!(guard_not_original(&orig, &link).is_err());
        assert!(guard_not_original(&orig, &d.join("b.pdf")).is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn line_boxes_merge() {
        let b = vec![
            PtRect {
                x: 0.0,
                y: 0.0,
                w: 5.0,
                h: 10.0,
            },
            PtRect {
                x: 5.0,
                y: 0.0,
                w: 5.0,
                h: 10.0,
            },
            PtRect {
                x: 0.0,
                y: 20.0,
                w: 5.0,
                h: 10.0,
            },
        ];
        let m = merge_line_boxes(b);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].w, 10.0);
    }
}
