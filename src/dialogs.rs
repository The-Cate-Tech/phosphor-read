// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Dialogs: autofill profiles, fill previews, page tools, signature pad,
//! Phosphor link, about.

use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::json;

use crate::bus::{self, Bus};
use crate::pages::{self, Job, Run};
use crate::pdf::{self, FieldKind};
use crate::profiles::{self, Keyring, Profile, Store};
use crate::settings;
use crate::window::{APP_ID, App, Undo};

type Reply = Box<dyn Fn(serde_json::Value)>;
type Strokes = Rc<RefCell<Vec<Vec<(f64, f64)>>>>;
type ToolCtx = Rc<(Rc<App>, PathBuf, u32, Option<String>, adw::EntryRow)>;
type Refill = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

fn store() -> Store<Keyring> {
    Store::new(Store::<Keyring>::default_dir(), Keyring::default())
}

fn alert(a: &App, heading: &str, body: &str) {
    let d = adw::AlertDialog::new(Some(heading), Some(body));
    d.add_response("ok", "OK");
    d.present(Some(&a.win));
}

// ---------------------------------------------------------------- profiles

/// The active profile, if autofill is on and one is chosen (or there's one).
fn active_profile(a: &App) -> Result<Profile, String> {
    if !a.settings.borrow().autofill {
        return Err("Autofill profiles are off. Turn them on in Manage Autofill Profiles.".into());
    }
    let (list, bad) = store().load_all();
    if list.is_empty() {
        return Err(if bad.is_empty() {
            "You don't have an autofill profile yet. Make one in Manage Autofill Profiles.".into()
        } else {
            format!("Your profiles couldn't be read: {}", bad.join("; "))
        });
    }
    let want = a.settings.borrow().active_profile.clone();
    Ok(want
        .and_then(|id| list.iter().find(|p| p.id == id).cloned())
        .unwrap_or_else(|| list[0].clone()))
}

/// Run something that needs saved profiles, once the keyring is awake.
///
/// If the keyring is locked, reading a key makes the desktop ask for a password
/// and wait. Done here, on another thread, so the window stays alive meanwhile;
/// after this the quick reads on the main thread find it unlocked.
pub fn with_keyring(a: &Rc<App>, then: impl FnOnce(&Rc<App>) + 'static) {
    if !a.settings.borrow().autofill || store().ids().is_empty() {
        return then(a);
    }
    let a = a.clone();
    glib::spawn_future_local(async move {
        let _ = gio::spawn_blocking(|| {
            let _ = store().load_all();
        })
        .await;
        then(&a);
    });
}

pub fn active_profile_keys(a: &App) -> Vec<String> {
    active_profile(a)
        .map(|p| p.usable_keys())
        .unwrap_or_default()
}

pub fn profiles(a: &Rc<App>) {
    with_keyring(a, show_profiles);
}

fn show_profiles(a: &Rc<App>) {
    let dlg = adw::PreferencesDialog::builder()
        .title("Autofill Profiles")
        .search_enabled(false)
        .content_width(620)
        .build();
    let holder: Rc<RefCell<Option<adw::PreferencesPage>>> = Rc::default();
    rebuild_profiles(a, &dlg, &holder);
    dlg.present(Some(&a.win));
}

fn rebuild_profiles(
    a: &Rc<App>,
    dlg: &adw::PreferencesDialog,
    holder: &Rc<RefCell<Option<adw::PreferencesPage>>>,
) {
    if let Some(old) = holder.borrow_mut().take() {
        dlg.remove(&old);
    }
    let page = adw::PreferencesPage::new();
    let again = {
        let a = a.clone();
        let dlg = dlg.clone();
        let holder = holder.clone();
        Rc::new(move || {
            let (a, dlg, holder) = (a.clone(), dlg.clone(), holder.clone());
            glib::idle_add_local_once(move || rebuild_profiles(&a, &dlg, &holder));
        })
    };

    let on = a.settings.borrow().autofill;
    let intro = adw::PreferencesGroup::builder()
        .title("Autofill")
        .description(
            "Off unless you turn it on. When it's on, Read can fill the name, address and other \
             details you retype on every form, from profiles you make here.\n\n\
             • Profiles stay on this computer. Nothing is sent anywhere.\n\
             • Each profile is encrypted, and its key is kept in your desktop keyring, not next to the file.\n\
             • Read only fills a form after you see and approve what goes where.",
        )
        .build();
    let sw = adw::SwitchRow::builder()
        .title("Use autofill profiles")
        .subtitle(if on {
            "On"
        } else {
            "Off — nothing is stored"
        })
        .active(on)
        .build();
    {
        let a = a.clone();
        let again = again.clone();
        sw.connect_active_notify(move |sw| {
            let want = sw.is_active();
            if want == a.settings.borrow().autofill {
                return;
            }
            let (a, again, sw) = (a.clone(), again.clone(), sw.clone());
            // The keyring may stop to ask for its password, so check it off the
            // main thread, or the window would freeze until it's answered.
            sw.set_sensitive(false);
            glib::spawn_future_local(async move {
                if want {
                    let probe = gio::spawn_blocking(keyring_probe).await;
                    if let Err(e) = probe
                        .unwrap_or_else(|_| Err("The keyring check stopped unexpectedly.".into()))
                    {
                        sw.set_sensitive(true);
                        sw.set_active(false);
                        alert(&a, "Keyring Not Available", &e);
                        return;
                    }
                }
                {
                    let mut s = a.settings.borrow_mut();
                    s.autofill = want;
                    s.save();
                }
                again();
            });
        });
    }
    intro.add(&sw);
    page.add(&intro);

    if on {
        let (list, bad) = store().load_all();
        let group = adw::PreferencesGroup::builder()
            .title("Profiles")
            .description("Edit a value and press Enter (or the ✓) to save it.")
            .build();
        if !list.is_empty() {
            let names =
                gtk::StringList::new(&list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>());
            let active_id = a.settings.borrow().active_profile.clone();
            let idx = active_id
                .and_then(|id| list.iter().position(|p| p.id == id))
                .unwrap_or(0);
            let combo = adw::ComboRow::builder()
                .title("Profile used for filling")
                .model(&names)
                .selected(idx as u32)
                .build();
            let ids: Vec<String> = list.iter().map(|p| p.id.clone()).collect();
            let a2 = a.clone();
            combo.connect_selected_notify(move |c| {
                if let Some(id) = ids.get(c.selected() as usize) {
                    let mut s = a2.settings.borrow_mut();
                    s.active_profile = Some(id.clone());
                    s.save();
                }
            });
            group.add(&combo);
        }
        for p in &list {
            let filled = p.fields.iter().filter(|(_, v)| !v.is_empty()).count();
            let exp = adw::ExpanderRow::builder()
                .title(glib::markup_escape_text(&p.name))
                .subtitle(format!(
                    "{filled} saved value{}",
                    if filled == 1 { "" } else { "s" }
                ))
                .build();
            for (k, v) in &p.fields {
                let row = adw::EntryRow::builder()
                    .title(glib::markup_escape_text(k))
                    .text(v)
                    .show_apply_button(true)
                    .build();
                let (pid, key, a2) = (p.id.clone(), k.clone(), a.clone());
                row.connect_apply(move |r| {
                    let mut st = store();
                    match st.load(&pid) {
                        Ok(mut prof) => {
                            prof.set(&key, &r.text());
                            match st.save(&prof) {
                                Ok(()) => a2.toast(&format!("Saved {key}")),
                                Err(e) => a2.toast(&e),
                            }
                        }
                        Err(e) => a2.toast(&e),
                    }
                });
                exp.add_row(&row);
            }
            let add = adw::EntryRow::builder()
                .title("Add a field (type its name, e.g. Employer)")
                .show_apply_button(true)
                .build();
            {
                let (pid, again, a2) = (p.id.clone(), again.clone(), a.clone());
                add.connect_apply(move |r| {
                    let name = r.text().trim().to_string();
                    if name.is_empty() {
                        return;
                    }
                    let mut st = store();
                    if let Ok(mut prof) = st.load(&pid) {
                        prof.set(&name, "");
                        if let Err(e) = st.save(&prof) {
                            a2.toast(&e);
                        }
                    }
                    again();
                });
            }
            exp.add_row(&add);
            let (del, del_b) = danger_row(
                "Delete this profile",
                "Permanent: the file and its key are destroyed",
                true,
            );
            {
                let (pid, name, again, a2) =
                    (p.id.clone(), p.name.clone(), again.clone(), a.clone());
                del_b.connect_clicked(move |_| {
                    let again = again.clone();
                    let pid = pid.clone();
                    let a3 = a2.clone();
                    confirm_delete(
                        &a2,
                        &format!("Delete “{name}”?"),
                        "This is permanent. Read deletes the profile file and destroys its encryption \
                         key in your keyring. Even if your drive keeps an old copy of the file (SSDs \
                         and some filesystems do), it can't be read without that key. Read can't bring \
                         it back either.",
                        move || {
                            match store().delete(&pid) {
                                Ok(()) => a3.toast("Profile deleted"),
                                Err(e) => a3.toast(&e),
                            }
                            again();
                        },
                    );
                });
            }
            exp.add_row(&del);
            group.add(&exp);
        }
        let new_row = adw::EntryRow::builder()
            .title("New profile name (e.g. Home, Work)")
            .show_apply_button(true)
            .build();
        {
            let (again, a2) = (again.clone(), a.clone());
            new_row.connect_apply(move |r| {
                let name = r.text().trim().to_string();
                if name.is_empty() {
                    return;
                }
                let p = Profile::new(&name);
                match store().save(&p) {
                    Ok(()) => {
                        let mut s = a2.settings.borrow_mut();
                        if s.active_profile.is_none() {
                            s.active_profile = Some(p.id.clone());
                            s.save();
                        }
                    }
                    Err(e) => alert(&a2, "Couldn't Create Profile", &e),
                }
                again();
            });
        }
        group.add(&new_row);
        for b in bad {
            group.add(
                &adw::ActionRow::builder()
                    .title("A profile couldn't be read")
                    .subtitle(glib::markup_escape_text(&b))
                    .build(),
            );
        }
        page.add(&group);
    }

    // Erase
    let erase = adw::PreferencesGroup::builder()
        .title("Erase")
        .description(
            "Deleting is permanent and quick. Read removes each profile's key from your keyring \
             first, then the file, so leftovers on the drive can't be read. Turning autofill off \
             stops Read from using profiles but doesn't delete them — use the button below for that.",
        )
        .build();
    let n_profiles = store().ids().len();
    let (all, all_b) = danger_row(
        &format!("Delete all profiles ({n_profiles})"),
        "Every profile and its key",
        n_profiles > 0,
    );
    {
        let (again, a2) = (again.clone(), a.clone());
        all_b.connect_clicked(move |_| {
            let again = again.clone();
            let a3 = a2.clone();
            confirm_delete(
                &a2,
                "Delete All Profiles?",
                "Every autofill profile and its key will be destroyed. This can't be undone.",
                move || {
                    match store().delete_all() {
                        Ok(n) => a3.toast(&format!("Deleted {n} profile(s)")),
                        Err(e) => a3.toast(&e),
                    }
                    {
                        let mut s = a3.settings.borrow_mut();
                        s.active_profile = None;
                        s.save();
                    }
                    again();
                },
            );
        });
    }
    erase.add(&all);
    let sig_path = signature_path();
    let (sig, sig_b) = danger_row(
        "Saved signature",
        if sig_path.exists() {
            "Your drawn signature image"
        } else {
            "None saved"
        },
        sig_path.exists(),
    );
    {
        let (again, a2) = (again.clone(), a.clone());
        sig_b.connect_clicked(move |_| {
            let again = again.clone();
            let a3 = a2.clone();
            confirm_delete(
                &a2,
                "Delete Saved Signature?",
                "Your drawn signature image will be removed from this computer. You can draw a new one any time.",
                move || {
                    let _ = std::fs::remove_file(signature_path());
                    *a3.signature.borrow_mut() = None;
                    a3.toast("Saved signature deleted");
                    again();
                },
            );
        });
    }
    erase.add(&sig);
    page.add(&erase);
    dlg.add(&page);
    *holder.borrow_mut() = Some(page);
}

fn danger_row(title: &str, subtitle: &str, enabled: bool) -> (adw::ActionRow, gtk::Button) {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(title))
        .subtitle(glib::markup_escape_text(subtitle))
        .build();
    let b = gtk::Button::builder()
        .label("Delete…")
        .valign(gtk::Align::Center)
        .css_classes(["destructive-action"])
        .sensitive(enabled)
        .build();
    row.add_suffix(&b);
    (row, b)
}

fn confirm_delete(a: &App, heading: &str, body: &str, then: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(heading), Some(body));
    d.add_response("cancel", "Cancel");
    d.add_response("delete", "Delete Permanently");
    d.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "delete" {
            then();
        }
    });
    d.present(Some(&a.win));
}

/// Make sure the Secret Service works before storing anything.
fn keyring_probe() -> Result<(), String> {
    use profiles::KeyStore;
    let mut k = Keyring::default();
    let id = format!("probe{}", profiles::new_id());
    k.put(&id, &[7u8; 32])?;
    let back = k.get(&id)?;
    k.remove(&id)?;
    if back == Some([7u8; 32]) {
        Ok(())
    } else {
        Err("The keyring didn't return what was stored.".into())
    }
}

/// Field → profile key guesses for the open form, then a preview.
pub fn fill_from_profile(a: &Rc<App>) {
    with_keyring(a, show_fill);
}

fn show_fill(a: &Rc<App>) {
    let fields = match a.pdf.borrow().as_ref() {
        Some(p) => p.fields(),
        None => return,
    };
    let fills: Vec<(i32, String)> = fields
        .iter()
        .filter(|f| {
            matches!(
                f.kind,
                FieldKind::Text {
                    password: false,
                    ..
                }
            ) && !f.read_only
        })
        .filter_map(|f| profiles::guess_key(&f.name, &f.label).map(|k| (f.id, k.to_string())))
        .collect();
    if fields.is_empty() {
        a.toast("This PDF has no form fields.");
        return;
    }
    preview_fill(a, fills, None, false, Box::new(|_| {}));
}

/// The one place fills are applied: always after the user sees a preview.
/// Values come only from the active profile.
pub fn preview_fill(
    a: &Rc<App>,
    fills: Vec<(i32, String)>,
    reason: Option<String>,
    from_phosphor: bool,
    reply: Reply,
) {
    let profile = match active_profile(a) {
        Ok(p) => p,
        Err(e) => {
            if !from_phosphor {
                alert(a, "Autofill", &e);
            }
            reply(bus::err(e));
            return;
        }
    };
    let fields = a
        .pdf
        .borrow()
        .as_ref()
        .map(|p| p.fields())
        .unwrap_or_default();
    let mut rows = Vec::new();
    for (id, key) in fills {
        let Some(f) = fields.iter().find(|f| f.id == id) else {
            continue;
        };
        let Some(v) = profile.get(&key) else { continue };
        if f.read_only {
            continue;
        }
        rows.push((f.clone(), key, v.to_owned()));
    }
    if rows.is_empty() {
        let msg = format!(
            "Nothing in the profile “{}” matches this form's fields. Fill it by hand, then use Save Answers to Profile.",
            profile.name
        );
        if !from_phosphor {
            alert(a, "Nothing to Fill", &msg);
        }
        reply(bus::err(msg));
        return;
    }
    let body = if from_phosphor {
        format!(
            "Phosphor suggests these fills{}. Values come from your profile “{}”. Untick anything that's wrong.",
            reason.map(|r| format!(" ({r})")).unwrap_or_default(),
            profile.name
        )
    } else {
        format!(
            "From your profile “{}”. Untick anything that's wrong.",
            profile.name
        )
    };
    let d = adw::AlertDialog::new(Some("Fill These Fields?"), Some(&body));
    let lb = gtk::ListBox::builder()
        .css_classes(["boxed-list"])
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let mut checks = Vec::new();
    for (f, key, v) in &rows {
        let c = gtk::CheckButton::builder().active(true).build();
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&format!("{} → {}", key, v)))
            .subtitle(glib::markup_escape_text(&format!(
                "Page {} · field “{}”{}",
                f.page + 1,
                f.label,
                if f.value.is_empty() {
                    String::new()
                } else {
                    format!(" · replaces “{}”", f.value)
                }
            )))
            .activatable_widget(&c)
            .build();
        row.add_prefix(&c);
        lb.append(&row);
        checks.push(c);
    }
    let sw = gtk::ScrolledWindow::builder()
        .child(&lb)
        .propagate_natural_height(true)
        .max_content_height(360)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    d.set_extra_child(Some(&sw));
    d.add_response("cancel", "Don't Fill");
    d.add_response("fill", "Fill Selected");
    d.set_response_appearance("fill", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("fill"));
    d.set_close_response("cancel");
    let a2 = a.clone();
    d.connect_response(None, move |_, r| {
        if r != "fill" {
            journal(
                json!({"tool": "propose_fill", "from_phosphor": from_phosphor, "applied": false}),
            );
            reply(bus::ok(json!({"applied": 0, "declined": true})));
            return;
        }
        let mut old = Vec::new();
        let mut applied = Vec::new();
        if let Some(p) = a2.pdf.borrow().as_ref() {
            for ((f, key, v), c) in rows.iter().zip(&checks) {
                if !c.is_active() {
                    continue;
                }
                if let Ok(prev) = p.set_field(f.id, v) {
                    old.push((f.id, prev));
                    applied.push(json!({"field_id": f.id, "profile_key": key}));
                }
            }
        }
        let n = applied.len();
        if n > 0 {
            a2.undo.borrow_mut().push(Undo::Fill { old });
            a2.filled.set(true);
            a2.set_dirty(true);
            a2.invalidate();
            a2.refresh_fields();
            a2.toast(&format!("Filled {n} field(s). Ctrl+Z undoes it."));
        }
        // The journal records which fields and keys, never the values.
        journal(
            json!({"tool": "propose_fill", "from_phosphor": from_phosphor, "applied": applied}),
        );
        reply(bus::ok(json!({"applied": n})));
    });
    d.present(Some(&a.win));
}

/// After filling by hand: offer to keep the answers in the profile.
pub fn save_to_profile(a: &Rc<App>) {
    with_keyring(a, show_save_to_profile);
}

fn show_save_to_profile(a: &Rc<App>) {
    let profile = match active_profile(a) {
        Ok(p) => p,
        Err(e) => return alert(a, "Autofill", &e),
    };
    let fields = a
        .pdf
        .borrow()
        .as_ref()
        .map(|p| p.fields())
        .unwrap_or_default();
    let mut rows = Vec::new();
    for f in &fields {
        if !matches!(
            f.kind,
            FieldKind::Text {
                password: false,
                ..
            }
        ) || f.value.trim().is_empty()
        {
            continue;
        }
        if let Some(k) = profiles::guess_key(&f.name, &f.label)
            && k != profiles::CITY_LINE
            && profile.get(k).as_deref() != Some(f.value.as_str())
            && !rows.iter().any(|(kk, _): &(String, String)| kk == k)
        {
            rows.push((k.to_string(), f.value.clone()));
        }
    }
    if rows.is_empty() {
        alert(
            a,
            "Nothing New to Save",
            "No filled field matches a profile entry, or the profile already has these values.",
        );
        return;
    }
    let d = adw::AlertDialog::new(
        Some("Save to Profile?"),
        Some(&format!(
            "These answers would be saved, encrypted, in “{}”. Untick anything you don't want kept.",
            profile.name
        )),
    );
    let lb = gtk::ListBox::builder()
        .css_classes(["boxed-list"])
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let mut checks = Vec::new();
    for (k, v) in &rows {
        let c = gtk::CheckButton::builder().active(true).build();
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(k))
            .subtitle(glib::markup_escape_text(v))
            .activatable_widget(&c)
            .build();
        row.add_prefix(&c);
        lb.append(&row);
        checks.push(c);
    }
    d.set_extra_child(Some(&lb));
    d.add_response("cancel", "Cancel");
    d.add_response("save", "Save");
    d.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    let a2 = a.clone();
    d.connect_response(None, move |_, r| {
        if r != "save" {
            return;
        }
        let mut profile = profile.clone();
        for ((k, v), c) in rows.iter().zip(&checks) {
            if c.is_active() {
                profile.set(k, v);
            }
        }
        match store().save(&profile) {
            Ok(()) => a2.toast(&format!("Saved to “{}”", profile.name)),
            Err(e) => alert(&a2, "Not Saved", &e),
        }
    });
    d.present(Some(&a.win));
}

fn journal(entry: serde_json::Value) {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = settings::state_dir();
    let _ = std::fs::create_dir_all(&dir);
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut e = entry;
    if let Some(o) = e.as_object_mut() {
        o.insert("time".into(), json!(secs));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join("journal.jsonl"))
    {
        let _ = writeln!(f, "{e}");
    }
}

// ---------------------------------------------------------------- signature

pub fn signature_path() -> PathBuf {
    settings::data_dir().join("signature.png")
}

pub fn load_saved_signature() -> Option<cairo::ImageSurface> {
    let mut f = std::fs::File::open(signature_path()).ok()?;
    cairo::ImageSurface::create_from_png(&mut f).ok()
}

pub fn draw_signature(a: &Rc<App>) {
    let strokes: Strokes = Rc::default();
    let blue = Rc::new(std::cell::Cell::new(false));
    let pad = gtk::DrawingArea::builder()
        .content_width(560)
        .content_height(200)
        .css_classes(["pr-sigpad"])
        .build();
    {
        let strokes = strokes.clone();
        let blue = blue.clone();
        pad.set_draw_func(move |_, cr, w, h| {
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.25);
            cr.set_line_width(1.0);
            cr.move_to(24.0, h as f64 - 46.0);
            cr.line_to(w as f64 - 24.0, h as f64 - 46.0);
            let _ = cr.stroke();
            ink(cr, blue.get());
            cr.set_line_width(3.0);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_join(cairo::LineJoin::Round);
            for s in strokes.borrow().iter() {
                path(cr, s, 0.0, 0.0, 1.0);
                let _ = cr.stroke();
            }
        });
    }
    let drag = gtk::GestureDrag::new();
    {
        let strokes = strokes.clone();
        drag.connect_drag_begin(move |_, x, y| strokes.borrow_mut().push(vec![(x, y)]));
    }
    {
        let strokes = strokes.clone();
        let pad2 = pad.clone();
        drag.connect_drag_update(move |g, dx, dy| {
            if let Some((x, y)) = g.start_point() {
                if let Some(s) = strokes.borrow_mut().last_mut() {
                    s.push((x + dx, y + dy));
                }
                pad2.queue_draw();
            }
        });
    }
    pad.add_controller(drag);

    let clear = gtk::Button::with_label("Clear");
    let color = gtk::DropDown::from_strings(&["Black ink", "Blue ink"]);
    let keep = gtk::CheckButton::with_label("Keep this signature on this computer for next time");
    let note = gtk::Label::builder()
        .label(
            "This is a drawn signature: a picture of your handwriting placed on the page. It shows \
             intent, like signing on paper, but it doesn't prove who signed or that the file wasn't \
             changed afterwards. Cryptographic digital signatures (which do) come in a later version.\n\
             If you keep it, it's saved as an image only your account can read (0600). It isn't \
             encrypted. Delete it any time in Manage Autofill Profiles.",
        )
        .wrap(true)
        .xalign(0.0)
        .max_width_chars(70)
        .css_classes(["dim-label", "caption"])
        .build();
    let use_b = gtk::Button::builder()
        .label("Use Signature")
        .css_classes(["suggested-action"])
        .build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&clear);
    row.append(&color);
    let sp = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    row.append(&sp);
    row.append(&use_b);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.set_margin_top(6);
    body.set_margin_bottom(18);
    let hint = gtk::Label::builder()
        .label("Sign with your mouse, touchpad, pen or finger.")
        .xalign(0.0)
        .build();
    body.append(&hint);
    body.append(&pad);
    body.append(&row);
    body.append(&keep);
    body.append(&note);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&body));
    let dlg = adw::Dialog::builder()
        .title("Draw Signature")
        .child(&tv)
        .build();
    {
        let strokes = strokes.clone();
        let pad2 = pad.clone();
        clear.connect_clicked(move |_| {
            strokes.borrow_mut().clear();
            pad2.queue_draw();
        });
    }
    {
        let blue = blue.clone();
        let pad2 = pad.clone();
        color.connect_selected_notify(move |d| {
            blue.set(d.selected() == 1);
            pad2.queue_draw();
        });
    }
    {
        let a = a.clone();
        let dlg2 = dlg.clone();
        use_b.connect_clicked(move |_| {
            let s = strokes.borrow();
            let Some(img) = render_signature(&s, blue.get()) else {
                a.toast("Draw your signature first.");
                return;
            };
            if keep.is_active()
                && let Err(e) = save_signature(&img)
            {
                a.toast(&format!("Signature not kept: {e}"));
            }
            *a.signature.borrow_mut() = Some(img);
            a.set_tool(crate::window::Tool::Sign);
            a.toast("Click the page where the signature goes, or drag a box for its size.");
            dlg2.close();
        });
    }
    dlg.present(Some(&a.win));
}

fn ink(cr: &cairo::Context, blue: bool) {
    if blue {
        cr.set_source_rgb(0.07, 0.16, 0.55);
    } else {
        cr.set_source_rgb(0.05, 0.05, 0.07);
    }
}

fn path(cr: &cairo::Context, s: &[(f64, f64)], ox: f64, oy: f64, k: f64) {
    if let Some((x, y)) = s.first() {
        cr.move_to((x - ox) * k, (y - oy) * k);
        if s.len() == 1 {
            cr.line_to((x - ox) * k + 0.1, (y - oy) * k);
        }
        for (x, y) in &s[1..] {
            cr.line_to((x - ox) * k, (y - oy) * k);
        }
    }
}

/// Crop to the ink, render at 3x on a transparent background.
fn render_signature(strokes: &[Vec<(f64, f64)>], blue: bool) -> Option<cairo::ImageSurface> {
    let pts: Vec<(f64, f64)> = strokes.iter().flatten().copied().collect();
    if pts.len() < 3 {
        return None;
    }
    let pad = 6.0;
    let x0 = pts.iter().map(|p| p.0).fold(f64::MAX, f64::min) - pad;
    let y0 = pts.iter().map(|p| p.1).fold(f64::MAX, f64::min) - pad;
    let x1 = pts.iter().map(|p| p.0).fold(f64::MIN, f64::max) + pad;
    let y1 = pts.iter().map(|p| p.1).fold(f64::MIN, f64::max) + pad;
    let k = 2.0;
    let w = ((x1 - x0) * k).ceil() as i32;
    let h = ((y1 - y0) * k).ceil() as i32;
    let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, w.max(1), h.max(1)).ok()?;
    {
        let cr = cairo::Context::new(&surf).ok()?;
        ink(&cr, blue);
        cr.set_line_width(3.0 * k);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        for s in strokes {
            path(&cr, s, x0, y0, k);
            let _ = cr.stroke();
        }
    }
    Some(surf)
}

fn save_signature(img: &cairo::ImageSurface) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let p = signature_path();
    if let Some(d) = p.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(d)
            .map_err(|e| e.to_string())?;
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&p)
        .map_err(|e| e.to_string())?;
    img.write_to_png(&mut f).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- page tools

pub fn page_tools(a: &Rc<App>) {
    let page = adw::PreferencesPage::new();
    let have_qpdf = pages::qpdf_available();
    let (path, n_pages, pw) = match a.pdf.borrow().as_ref() {
        Some(p) => (Some(p.path.clone()), p.n_pages() as u32, p.password.clone()),
        None => (None, 0, None),
    };
    if !have_qpdf {
        let g = adw::PreferencesGroup::builder()
            .title("qpdf is needed")
            .description("Page tools use the qpdf program. Install it, then reopen this window:\n  Rocky/Alma: sudo dnf install --enablerepo=crb qpdf (the RPM already has it)\n  Fedora: sudo dnf install qpdf\n  Debian/Ubuntu: sudo apt install qpdf\n  Arch: sudo pacman -S qpdf")
            .build();
        page.add(&g);
    }

    if let Some(path) = path.clone() {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut desc = format!(
            "{name} · {n_pages} page{}",
            if n_pages == 1 { "" } else { "s" }
        );
        if a.dirty.get() {
            desc.push_str("\nThese tools work on the file as it is on disk. Your unsaved fills and marks aren't included — save a copy first and open it if you want them.");
        }
        let g = adw::PreferencesGroup::builder()
            .title("This File")
            .description(glib::markup_escape_text(&desc))
            .build();
        let ranges = adw::EntryRow::builder()
            .title("Pages (like 1-3, 5, 8-z)")
            .text("1-z")
            .build();
        g.add(&ranges);
        let mk = |title: &str, sub: &str| {
            let r = adw::ActionRow::builder()
                .title(title)
                .subtitle(sub)
                .activatable(true)
                .sensitive(have_qpdf)
                .build();
            r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            r
        };
        let keep = mk(
            "Keep Only These Pages",
            "Extract or reorder: pages come out in the order you type",
        );
        let del = mk("Delete These Pages", "Everything else is kept, in order");
        let rot = mk("Rotate These Pages 90° Right", "");
        let rot2 = mk("Rotate These Pages 180°", "");
        let rot3 = mk("Rotate These Pages 90° Left", "");
        for r in [&keep, &del, &rot, &rot2, &rot3] {
            g.add(r);
        }
        let split = adw::SpinRow::builder()
            .title("Split Every N Pages")
            .subtitle("Writes one file per part into a folder you pick")
            .adjustment(&gtk::Adjustment::new(
                1.0,
                1.0,
                n_pages.max(1) as f64,
                1.0,
                5.0,
                0.0,
            ))
            .sensitive(have_qpdf)
            .build();
        let split_go = gtk::Button::builder()
            .label("Split…")
            .valign(gtk::Align::Center)
            .build();
        split.add_suffix(&split_go);
        g.add(&split);
        let comp = mk(
            "Compress (Lossless)",
            "Packs the file's structure tighter. Images aren't touched, so nothing gets blurrier.",
        );
        g.add(&comp);
        page.add(&g);

        let ctx = Rc::new((a.clone(), path.clone(), n_pages, pw.clone(), ranges.clone()));
        let pick = |ctx: &ToolCtx| -> Option<Vec<u32>> {
            match pages::parse_ranges(&ctx.4.text(), ctx.2) {
                Ok(v) => Some(v),
                Err(e) => {
                    ctx.0.toast(&e);
                    None
                }
            }
        };
        {
            let ctx = ctx.clone();
            keep.connect_activated(move |_| {
                if let Some(p) = pick(&ctx) {
                    run_job(
                        &ctx.0,
                        Job::Pick { pages: p },
                        &ctx.1,
                        ctx.2,
                        ctx.3.clone(),
                        "pages",
                    );
                }
            });
        }
        {
            let ctx = ctx.clone();
            del.connect_activated(move |_| {
                if let Some(p) = pick(&ctx) {
                    run_job(
                        &ctx.0,
                        Job::Delete { pages: p },
                        &ctx.1,
                        ctx.2,
                        ctx.3.clone(),
                        "pages removed",
                    );
                }
            });
        }
        for (row, deg) in [(&rot, 90), (&rot2, 180), (&rot3, 270)] {
            let ctx = ctx.clone();
            row.connect_activated(move |_| {
                if let Some(p) = pick(&ctx) {
                    run_job(
                        &ctx.0,
                        Job::Rotate {
                            pages: p,
                            degrees: deg,
                        },
                        &ctx.1,
                        ctx.2,
                        ctx.3.clone(),
                        "rotated",
                    );
                }
            });
        }
        {
            let ctx = ctx.clone();
            let split = split.clone();
            split_go.connect_clicked(move |_| {
                let every = split.value() as u32;
                let d = gtk::FileDialog::builder()
                    .title("Folder for the Parts")
                    .modal(true)
                    .build();
                if let Some(dir) = ctx.1.parent() {
                    d.set_initial_folder(Some(&gio::File::for_path(dir)));
                }
                let ctx = ctx.clone();
                d.select_folder(Some(&ctx.0.win.clone()), gio::Cancellable::NONE, move |r| {
                    if let Ok(f) = r
                        && let Some(dir) = f.path()
                    {
                        spawn_job(
                            &ctx.0,
                            Job::Split { every },
                            Run {
                                input: ctx.1.clone(),
                                password: ctx.3.clone(),
                                n_pages: ctx.2,
                                output: dir,
                            },
                        );
                    }
                });
            });
        }
        {
            let ctx = ctx.clone();
            comp.connect_activated(move |_| {
                run_job(
                    &ctx.0,
                    Job::Compress,
                    &ctx.1,
                    ctx.2,
                    ctx.3.clone(),
                    "compressed",
                );
            });
        }
    }

    // Merge
    let files: Rc<RefCell<Vec<PathBuf>>> =
        Rc::new(RefCell::new(path.clone().into_iter().collect()));
    let mg = adw::PreferencesGroup::builder()
        .title("Merge Files")
        .description("Combine PDFs into one new file, in this order.")
        .build();
    let lb = gtk::ListBox::builder()
        .css_classes(["boxed-list"])
        .selection_mode(gtk::SelectionMode::None)
        .build();
    mg.add(&lb);
    let add_b = gtk::Button::builder().label("Add Files…").build();
    let merge_b = gtk::Button::builder()
        .label("Merge…")
        .css_classes(["suggested-action"])
        .sensitive(have_qpdf)
        .build();
    let bb = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bb.set_margin_top(10);
    bb.set_halign(gtk::Align::End);
    bb.append(&add_b);
    bb.append(&merge_b);
    mg.add(&bb);
    page.add(&mg);

    let refill: Refill = Rc::default();
    let refill_fn: Rc<dyn Fn()> = {
        let (files, lb, refill) = (files.clone(), lb.clone(), Rc::downgrade(&refill));
        Rc::new(move || {
            while let Some(c) = lb.first_child() {
                lb.remove(&c);
            }
            let list = files.borrow().clone();
            if list.is_empty() {
                lb.append(
                    &adw::ActionRow::builder()
                        .title("No files yet")
                        .css_classes(["dim-label"])
                        .build(),
                );
            }
            for (i, f) in list.iter().enumerate() {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(
                        &f.file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    ))
                    .subtitle(glib::markup_escape_text(
                        &f.parent()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default(),
                    ))
                    .build();
                let up = gtk::Button::builder()
                    .icon_name("go-up-symbolic")
                    .valign(gtk::Align::Center)
                    .css_classes(["flat"])
                    .sensitive(i > 0)
                    .tooltip_text("Move up")
                    .build();
                let rm = gtk::Button::builder()
                    .icon_name("list-remove-symbolic")
                    .valign(gtk::Align::Center)
                    .css_classes(["flat"])
                    .tooltip_text("Remove from list")
                    .build();
                row.add_suffix(&up);
                row.add_suffix(&rm);
                let (files2, r2) = (files.clone(), refill.clone());
                up.connect_clicked(move |_| {
                    files2.borrow_mut().swap(i, i - 1);
                    if let Some(f) = r2.upgrade().and_then(|r| r.borrow().clone()) {
                        f();
                    }
                });
                let (files2, r2) = (files.clone(), refill.clone());
                rm.connect_clicked(move |_| {
                    files2.borrow_mut().remove(i);
                    if let Some(f) = r2.upgrade().and_then(|r| r.borrow().clone()) {
                        f();
                    }
                });
                lb.append(&row);
            }
        })
    };
    *refill.borrow_mut() = Some(refill_fn.clone());
    refill_fn();
    {
        let (a, files, refill) = (a.clone(), files.clone(), refill.clone());
        add_b.connect_clicked(move |_| {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("PDF documents"));
            filter.add_mime_type("application/pdf");
            filter.add_suffix("pdf");
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let d = gtk::FileDialog::builder()
                .title("Add PDFs")
                .filters(&filters)
                .modal(true)
                .build();
            let (files, refill) = (files.clone(), refill.clone());
            d.open_multiple(Some(&a.win), gio::Cancellable::NONE, move |r| {
                if let Ok(list) = r {
                    for i in 0..list.n_items() {
                        if let Some(p) = list
                            .item(i)
                            .and_downcast::<gio::File>()
                            .and_then(|f| f.path())
                        {
                            files.borrow_mut().push(p);
                        }
                    }
                    if let Some(f) = refill.borrow().clone() {
                        f();
                    }
                }
            });
        });
    }
    {
        let (a, files) = (a.clone(), files.clone());
        merge_b.connect_clicked(move |_| {
            let list = files.borrow().clone();
            if list.len() < 2 {
                a.toast("Add at least two files to merge.");
                return;
            }
            let first_for_name = list[0].clone();
            // If the open PDF is locked, qpdf needs its password for that file.
            let (input, password) = match a.pdf.borrow().as_ref() {
                Some(p) if list.contains(&p.path) => (p.path.clone(), p.password.clone()),
                _ => (list[0].clone(), None),
            };
            let a2 = a.clone();
            choose_output(&a, &first_for_name, "merged", move |out| {
                spawn_job(
                    &a2,
                    Job::Merge {
                        inputs: list.clone(),
                    },
                    Run {
                        input: input.clone(),
                        password: password.clone(),
                        n_pages: 0,
                        output: out,
                    },
                );
            });
        });
    }

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&page));
    let dlg = adw::Dialog::builder()
        .title("Page Tools")
        .child(&tv)
        .content_width(560)
        .content_height(680)
        .build();
    dlg.present(Some(&a.win));
}

fn run_job(a: &Rc<App>, job: Job, input: &Path, n: u32, pw: Option<String>, tag: &str) {
    let a2 = a.clone();
    let input2 = input.to_path_buf();
    choose_output(a, input, tag, move |out| {
        spawn_job(
            &a2,
            job.clone(),
            Run {
                input: input2.clone(),
                password: pw.clone(),
                n_pages: n,
                output: out,
            },
        );
    });
}

fn choose_output(a: &Rc<App>, input: &Path, tag: &str, then: impl Fn(PathBuf) + 'static) {
    let suggested = pdf::suggested_copy_path(input, tag);
    let d = gtk::FileDialog::builder()
        .title("Save As")
        .initial_name(
            suggested
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )
        .modal(true)
        .build();
    if let Some(dir) = suggested.parent() {
        d.set_initial_folder(Some(&gio::File::for_path(dir)));
    }
    d.save(Some(&a.win), gio::Cancellable::NONE, move |r| {
        if let Ok(f) = r
            && let Some(mut p) = f.path()
        {
            if p.extension().is_none() {
                p.set_extension("pdf");
            }
            then(p);
        }
    });
}

fn spawn_job(a: &Rc<App>, job: Job, run: Run) {
    let before = std::fs::metadata(&run.input).map(|m| m.len()).unwrap_or(0);
    let compress = matches!(job, Job::Compress);
    a.toast("Working…");
    let a = a.clone();
    glib::spawn_future_local(async move {
        let res = gio::spawn_blocking(move || pages::run(&job, &run)).await;
        match res {
            Ok(Ok(written)) => {
                let first = written.first().cloned();
                let mut title = if written.len() == 1 {
                    format!(
                        "Saved {}",
                        first
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    )
                } else {
                    format!("Wrote {} files", written.len())
                };
                if compress
                    && let Some(after) = first
                        .as_ref()
                        .and_then(|p| std::fs::metadata(p).ok())
                        .map(|m| m.len())
                {
                    title.push_str(&format!(" · {} → {}", human(before), human(after)));
                    if after >= before {
                        title.push_str(" (already compact)");
                    }
                }
                let t = adw::Toast::builder()
                    .title(glib::markup_escape_text(&title))
                    .timeout(8)
                    .build();
                if let Some(p) = first {
                    t.set_button_label(Some("Open"));
                    let a2 = a.clone();
                    t.connect_button_clicked(move |_| a2.request_open(p.clone()));
                }
                a.toasts.add_toast(t);
            }
            Ok(Err(e)) => alert(&a, "Page Tools", &e),
            Err(_) => alert(&a, "Page Tools", "The job stopped unexpectedly."),
        }
    });
}

fn human(b: u64) -> String {
    if b >= 1 << 20 {
        format!("{:.1} MB", b as f64 / 1048576.0)
    } else {
        format!("{} KB", b.div_ceil(1024))
    }
}

// ---------------------------------------------------------------- Phosphor link

pub fn start_bus(a: &Rc<App>) {
    let (tx, rx) = async_channel::unbounded::<bus::Request>();
    match Bus::start(tx) {
        Ok(b) => {
            *a.bus.borrow_mut() = Some(b);
            let w = Rc::downgrade(a);
            glib::spawn_future_local(async move {
                while let Ok(req) = rx.recv().await {
                    match w.upgrade() {
                        Some(a) => crate::window::handle_bus(&a, req),
                        None => break,
                    }
                }
            });
        }
        Err(e) => a.toast(&e),
    }
}

pub fn link(a: &Rc<App>) {
    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::builder()
        .title("Phosphor Link")
        .description(format!(
            "Off unless you turn it on. When it's on, Read opens a private connection point on this \
             computer that only your user account can use:\n{}\n\n\
             Phosphor (or another local model runner) can then read the open PDF's text, list its form \
             fields (names only, not what you typed), suggest which profile entry goes in which field, \
             and show you answers labelled as AI output with the page they came from.\n\n\
             It can't change anything on its own: every fill and every file it wants opened waits for \
             your OK. Nothing goes over the network.",
            bus::socket_path().display()
        ))
        .build();
    let on = a.settings.borrow().bus;
    let sw = adw::SwitchRow::builder()
        .title("Allow Phosphor to connect")
        .active(on)
        .build();
    let a2 = a.clone();
    sw.connect_active_notify(move |sw| {
        let want = sw.is_active();
        {
            let mut s = a2.settings.borrow_mut();
            s.bus = want;
            s.save();
        }
        if want {
            start_bus(&a2);
        } else {
            *a2.bus.borrow_mut() = None;
        }
    });
    g.add(&sw);
    let schema = adw::ActionRow::builder()
        .title("For developers")
        .subtitle(
            "phosphor-read --tool-schema prints the tools as OpenAI-style function definitions.",
        )
        .build();
    g.add(&schema);
    page.add(&g);
    let dlg = adw::PreferencesDialog::builder()
        .title("Phosphor Link")
        .content_width(560)
        .build();
    dlg.add(&page);
    dlg.present(Some(&a.win));
}

/// Fence for bus `open`: an existing, regular, readable .pdf file.
pub fn vet_open_path(p: &str) -> Result<PathBuf, String> {
    let path = Path::new(p);
    if !path.is_absolute() {
        return Err("Give an absolute path.".into());
    }
    let real = path
        .canonicalize()
        .map_err(|e| format!("Can't find that file: {e}"))?;
    let meta = std::fs::metadata(&real).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("That isn't a regular file.".into());
    }
    let is_pdf = real
        .extension()
        .map(|e| e.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false);
    if !is_pdf {
        return Err("Read only opens .pdf files.".into());
    }
    Ok(real)
}

pub fn confirm_bus_open(a: &Rc<App>, path: PathBuf, reply: Reply) {
    let d = adw::AlertDialog::new(
        Some("Phosphor Wants to Open a File"),
        Some(&format!("{}\n\nOpen it here?", path.display())),
    );
    d.add_response("no", "Don't Open");
    d.add_response("open", "Open");
    d.set_response_appearance("open", adw::ResponseAppearance::Suggested);
    d.set_close_response("no");
    let a2 = a.clone();
    d.connect_response(None, move |_, r| {
        if r == "open" {
            a2.request_open(path.clone());
            reply(bus::ok(json!({"opened": true})));
        } else {
            reply(bus::ok(json!({"opened": false, "declined": true})));
        }
    });
    d.present(Some(&a.win));
}

pub fn show_answer(a: &Rc<App>, text: &str, page: Option<i32>) {
    let label = gtk::Label::builder()
        .label("AI OUTPUT · from Phosphor")
        .xalign(0.0)
        .css_classes(["pr-ai-label", "caption"])
        .build();
    let cite = gtk::Label::builder()
        .label(match page {
            Some(p) => format!("About page {p}"),
            None => "No page cited".into(),
        })
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build();
    let body = gtk::Label::builder()
        .label(text)
        .wrap(true)
        .selectable(true)
        .xalign(0.0)
        .max_width_chars(70)
        .build();
    let sw = gtk::ScrolledWindow::builder()
        .child(&body)
        .propagate_natural_height(true)
        .max_content_height(420)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    b.set_margin_start(18);
    b.set_margin_end(18);
    b.set_margin_bottom(18);
    b.append(&label);
    b.append(&cite);
    b.append(&sw);
    if let Some(p) = page {
        let go = gtk::Button::builder()
            .label(format!("Go to Page {p}"))
            .halign(gtk::Align::Start)
            .build();
        let a2 = a.clone();
        go.connect_clicked(move |_| a2.go_to_page(p - 1));
        b.append(&go);
    }
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&b));
    let dlg = adw::Dialog::builder()
        .title("Answer")
        .child(&tv)
        .content_width(520)
        .build();
    dlg.present(Some(&a.win));
}

// ---------------------------------------------------------------- about, shortcuts

pub fn about(a: &Rc<App>) {
    let d = adw::AboutDialog::builder()
        .application_name("Phosphor Read")
        .application_icon(APP_ID)
        .developer_name("Dennis Godowsky, a.k.a. Cate-Tech")
        .version(env!("CARGO_PKG_VERSION"))
        .website("https://github.com/The-Cate-Tech/phosphor-read")
        .issue_url("https://github.com/The-Cate-Tech/phosphor-read/issues")
        .license_type(gtk::License::Gpl30)
        .copyright("© 2026 Dennis Walter Godowsky")
        .comments("Read PDFs, fill forms, highlight, add notes, sign, merge and split. No telemetry, no account, nothing leaves your computer unless you send it.")
        .build();
    d.add_legal_section(
        "Poppler",
        Some("The Poppler developers"),
        gtk::License::Gpl20,
        Some("Renders pages, fills forms and writes annotations. GPL-2.0-or-later, linked."),
    );
    d.add_legal_section(
        "qpdf",
        Some("Jay Berkenbilt and contributors"),
        gtk::License::Apache20,
        Some("Page tools. Run as a separate program, not linked."),
    );
    d.add_legal_section(
        "GTK, libadwaita, libsecret",
        Some("The GNOME Project"),
        gtk::License::Lgpl21,
        Some("LGPL-2.1-or-later. Full list of Rust crates in THIRD-PARTY.md."),
    );
    d.present(Some(&a.win));
}

pub fn shortcuts(a: &Rc<App>) {
    let rows = [
        ("Open", "Ctrl+O"),
        ("Save a copy", "Ctrl+S"),
        ("Search", "Ctrl+F"),
        ("Undo last mark or autofill", "Ctrl+Z"),
        ("Zoom in / out", "Ctrl+= / Ctrl+−, or Ctrl+scroll"),
        ("Fit width", "Ctrl+0"),
        ("Night page", "Ctrl+Shift+N"),
        ("Pages and outline", "F9"),
        ("Page tools", "Ctrl+P"),
        ("Select / Highlight / Note / Sign", "Alt+1 … Alt+4"),
        ("Copy selected text", "Ctrl+C"),
        ("Scroll by page", "Page Up / Page Down"),
        ("First / last page", "Home / End"),
        ("Close", "Ctrl+W or Ctrl+Q"),
    ];
    let g = adw::PreferencesGroup::new();
    for (t, k) in rows {
        let r = adw::ActionRow::builder().title(t).build();
        r.add_suffix(
            &gtk::Label::builder()
                .label(k)
                .css_classes(["dim-label"])
                .build(),
        );
        g.add(&r);
    }
    let page = adw::PreferencesPage::new();
    page.add(&g);
    let dlg = adw::PreferencesDialog::builder()
        .title("Keyboard Shortcuts")
        .build();
    dlg.add(&page);
    dlg.present(Some(&a.win));
    let _ = gdk::Display::default();
}
