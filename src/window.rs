// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The main window: page view, sidebar, search, tools, saving.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::bus::{self, Bus};
use crate::pdf::{self, Drag, FieldInfo, FieldKind, Pdf, PtRect};
use crate::settings::Settings;
use crate::theme::{Look, Themer};

pub const APP_ID: &str = "io.github.the_cate_tech.PhosphorRead";
const MIN_ZOOM: f64 = 0.25;
const MAX_ZOOM: f64 = 6.0;
const CACHE_PAGES: usize = 12;
/// Rendered pages kept in memory, in bytes. Two pages always stay.
const CACHE_BYTES: usize = 384 << 20;
const MAX_THUMBS: usize = 400;
const THUMB_W: f64 = 120.0;

/// Shown at the bottom of the window.
pub const CREDIT: &str = concat!(
    "Phosphor Read ",
    env!("CARGO_PKG_VERSION"),
    "  ·  By Dennis Godowsky, a.k.a. Cate-Tech"
);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Highlight,
    Note,
    Sign,
}

type RenderCache = VecDeque<(i32, i64, bool, u64, cairo::ImageSurface)>;
type WinAction = Box<dyn Fn(&Rc<App>)>;

pub enum Undo {
    Annot {
        page: i32,
        annot: poppler::Annot,
        what: &'static str,
    },
    Fill {
        old: Vec<(i32, String)>,
    },
}

/// One bound page in the list view.
struct Slot {
    page: Cell<i32>,
    overlay: gtk::Overlay,
    da: gtk::DrawingArea,
    fixed: gtk::Fixed,
    /// Live drag rectangle in widget pixels.
    band: Cell<Option<(f64, f64, f64, f64)>>,
}

pub struct App {
    pub win: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    pub settings: RefCell<Settings>,
    pub pdf: RefCell<Option<Pdf>>,
    themer: Themer,
    stack: gtk::Stack,
    search_btn: gtk::ToggleButton,
    title: adw::WindowTitle,
    split: adw::OverlaySplitView,
    model: gtk::StringList,
    list: gtk::ListView,
    scroller: gtk::ScrolledWindow,
    thumbs_model: gtk::StringList,
    thumbs: gtk::ListView,
    outline_box: gtk::ListBox,
    outline_stack: gtk::Stack,
    outline_pages: RefCell<Vec<Option<i32>>>,
    banner: adw::Banner,
    zoom_label: gtk::Label,
    save_btn: gtk::Button,
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    search_label: gtk::Label,
    tool_buttons: RefCell<Vec<(Tool, gtk::ToggleButton)>>,
    scale: Cell<f64>,
    fit: Cell<bool>,
    slots: RefCell<Vec<Rc<Slot>>>,
    cache: RefCell<RenderCache>,
    thumb_cache: RefCell<HashMap<(i32, bool, u64), gdk::Texture>>,
    generation: Cell<u64>,
    pub hits: RefCell<Vec<(i32, PtRect)>>,
    cur_hit: Cell<Option<usize>>,
    search_gen: Cell<u64>,
    selection: RefCell<Option<(i32, Vec<PtRect>, Drag)>>,
    pub tool: Cell<Tool>,
    pub signature: RefCell<Option<cairo::ImageSurface>>,
    pub undo: RefCell<Vec<Undo>>,
    pub dirty: Cell<bool>,
    /// A form field was changed since the file was opened.
    pub filled: Cell<bool>,
    /// Pages waiting to be drawn, and whether the worker is running.
    pending: RefCell<Vec<i32>>,
    pending_on: Cell<bool>,
    thumb_pending: RefCell<VecDeque<(i32, glib::WeakRef<gtk::Picture>)>>,
    thumb_on: Cell<bool>,
    /// Bumped by each jump, so an older one stops steering the view.
    reveal_gen: Cell<u64>,
    field_gen: Cell<u64>,
    subtitle_on: Cell<bool>,
    /// The Phosphor proposal on screen, if any (one at a time).
    pub proposal_open: Cell<bool>,
    pub bus: RefCell<Option<Bus>>,
    me: RefCell<Weak<App>>,
}

pub fn build(app: &adw::Application, file: Option<PathBuf>) -> Rc<App> {
    let settings = Settings::load();
    let themer = Themer::install();
    themer.apply(if settings.look == "system" {
        Look::System
    } else {
        Look::PhosphorModern
    });

    let win = adw::ApplicationWindow::builder()
        .application(app)
        .title("Phosphor Read")
        .default_width(1180)
        .default_height(860)
        .width_request(360)
        .height_request(420)
        .build();
    let toasts = adw::ToastOverlay::new();

    // Header
    let header = adw::HeaderBar::new();
    let title = adw::WindowTitle::new("Phosphor Read", "");
    header.set_title_widget(Some(&title));
    let open_btn = gtk::Button::builder()
        .icon_name("document-open-symbolic")
        .tooltip_text("Open a PDF (Ctrl+O)")
        .action_name("win.open")
        .build();
    let side_btn = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text("Pages and outline (F9)")
        .build();
    header.pack_start(&open_btn);
    header.pack_start(&side_btn);
    let menu = gio::Menu::new();
    let s1 = gio::Menu::new();
    s1.append(Some("Page Tools…"), Some("win.page-tools"));
    s1.append(Some("Draw Signature…"), Some("win.draw-signature"));
    menu.append_section(None, &s1);
    let s2 = gio::Menu::new();
    s2.append(Some("Fill From Profile…"), Some("win.fill-profile"));
    s2.append(Some("Save Answers to Profile…"), Some("win.save-profile"));
    s2.append(Some("Manage Autofill Profiles…"), Some("win.profiles"));
    menu.append_section(None, &s2);
    let s3 = gio::Menu::new();
    s3.append(Some("Use Desktop Colours"), Some("win.system-look"));
    s3.append(Some("Phosphor Link…"), Some("win.link"));
    s3.append(Some("Keyboard Shortcuts"), Some("win.shortcuts"));
    s3.append(Some("About Phosphor Read"), Some("win.about"));
    menu.append_section(None, &s3);
    let menu_btn = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .tooltip_text("Main menu")
        .primary(true)
        .build();
    let save_btn = gtk::Button::builder()
        .label("Save Copy")
        .tooltip_text("Save a copy with your changes (Ctrl+S). The original is never changed.")
        .action_name("win.save")
        .css_classes(["suggested-action"])
        .build();
    let night_btn = gtk::ToggleButton::builder()
        .icon_name("weather-clear-night-symbolic")
        .tooltip_text("Night page: dark page, light text (the file isn't changed)")
        .action_name("win.night")
        .build();
    let search_btn = gtk::ToggleButton::builder()
        .icon_name("system-search-symbolic")
        .tooltip_text("Search (Ctrl+F)")
        .sensitive(false)
        .build();
    header.pack_end(&menu_btn);
    header.pack_end(&save_btn);
    header.pack_end(&night_btn);
    header.pack_end(&search_btn);

    // Tool bar: tools on the left, zoom on the right
    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    toolbar.set_margin_start(8);
    toolbar.set_margin_end(8);
    toolbar.set_margin_top(4);
    toolbar.set_margin_bottom(4);
    let tools_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tools_box.add_css_class("linked");
    let mut tbs = Vec::new();
    let mut group: Option<gtk::ToggleButton> = None;
    for (tool, label, tip) in [
        (
            Tool::Select,
            "Select",
            "Select text to copy, highlight or ask Phosphor about",
        ),
        (
            Tool::Highlight,
            "Highlight",
            "Drag over text to highlight it",
        ),
        (Tool::Note, "Note", "Click to add a note"),
        (
            Tool::Sign,
            "Sign",
            "Click or drag to place your drawn signature",
        ),
    ] {
        let b = gtk::ToggleButton::builder()
            .label(label)
            .tooltip_text(tip)
            .build();
        if let Some(g) = &group {
            b.set_group(Some(g));
        } else {
            group = Some(b.clone());
            b.set_active(true);
        }
        tools_box.append(&b);
        tbs.push((tool, b));
    }
    toolbar.append(&tools_box);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    toolbar.append(&spacer);
    let zoom_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    zoom_box.add_css_class("linked");
    let zoom_out = gtk::Button::builder()
        .icon_name("zoom-out-symbolic")
        .action_name("win.zoom-out")
        .tooltip_text("Zoom out (Ctrl+−)")
        .build();
    let zoom_label = gtk::Label::builder()
        .label("100%")
        .css_classes(["pr-zoom"])
        .build();
    let zoom_in = gtk::Button::builder()
        .icon_name("zoom-in-symbolic")
        .action_name("win.zoom-in")
        .tooltip_text("Zoom in (Ctrl+=)")
        .build();
    let fit_btn = gtk::Button::builder()
        .label("Fit")
        .action_name("win.zoom-fit")
        .tooltip_text("Fit page width (Ctrl+0)")
        .build();
    zoom_box.append(&zoom_out);
    zoom_box.append(&zoom_label);
    zoom_box.append(&zoom_in);
    toolbar.append(&zoom_box);
    toolbar.append(&fit_btn);

    // Search bar
    let search_entry = gtk::SearchEntry::builder()
        .placeholder_text("Search this PDF")
        .width_chars(30)
        .build();
    let search_label = gtk::Label::builder().css_classes(["dim-label"]).build();
    let prev_b = gtk::Button::builder()
        .icon_name("go-up-symbolic")
        .tooltip_text("Previous match (Shift+Enter)")
        .build();
    let next_b = gtk::Button::builder()
        .icon_name("go-down-symbolic")
        .tooltip_text("Next match (Enter)")
        .build();
    let sbox = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    sbox.append(&search_entry);
    sbox.append(&search_label);
    let nav = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    nav.add_css_class("linked");
    nav.append(&prev_b);
    nav.append(&next_b);
    sbox.append(&nav);
    let search_bar = gtk::SearchBar::builder()
        .child(&sbox)
        .show_close_button(true)
        .build();
    search_bar.connect_entry(&search_entry);
    search_btn
        .bind_property("active", &search_bar, "search-mode-enabled")
        .bidirectional()
        .build();

    // Page list (virtualised)
    let model = gtk::StringList::new(&[]);
    let sel = gtk::NoSelection::new(Some(model.clone()));
    let factory = gtk::SignalListItemFactory::new();
    let list = gtk::ListView::builder()
        .model(&sel)
        .factory(&factory)
        .css_classes(["pr-pages"])
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .hexpand(true)
        .vexpand(true)
        .build();
    let banner = adw::Banner::new("");
    let content_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content_box.append(&banner);
    content_box.append(&scroller);

    // Sidebar: thumbnails and outline
    let thumbs_model = gtk::StringList::new(&[]);
    let tsel = gtk::SingleSelection::new(Some(thumbs_model.clone()));
    tsel.set_autoselect(false);
    let tfactory = gtk::SignalListItemFactory::new();
    let thumbs = gtk::ListView::builder()
        .model(&tsel)
        .factory(&tfactory)
        .single_click_activate(true)
        .css_classes(["navigation-sidebar", "pr-thumbs"])
        .build();
    let tscroll = gtk::ScrolledWindow::builder()
        .child(&thumbs)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let outline_box = gtk::ListBox::builder()
        .css_classes(["navigation-sidebar"])
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let oscroll = gtk::ScrolledWindow::builder()
        .child(&outline_box)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let outline_empty = adw::StatusPage::builder()
        .title("No Outline")
        .description("This PDF has no bookmarks.")
        .css_classes(["compact"])
        .build();
    let outline_stack = gtk::Stack::new();
    outline_stack.add_named(&oscroll, Some("list"));
    outline_stack.add_named(&outline_empty, Some("empty"));
    let vstack = adw::ViewStack::new();
    vstack.add_titled_with_icon(&tscroll, Some("pages"), "Pages", "view-grid-symbolic");
    vstack.add_titled_with_icon(
        &outline_stack,
        Some("outline"),
        "Outline",
        "view-list-symbolic",
    );
    let switcher = adw::ViewSwitcher::builder()
        .stack(&vstack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .margin_start(6)
        .margin_end(6)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    let side = gtk::Box::new(gtk::Orientation::Vertical, 0);
    side.append(&switcher);
    side.append(&vstack);
    let split = adw::OverlaySplitView::builder()
        .sidebar(&side)
        .content(&content_box)
        .min_sidebar_width(170.0)
        .max_sidebar_width(230.0)
        .show_sidebar(settings.sidebar)
        .build();
    side_btn
        .bind_property("active", &split, "show-sidebar")
        .bidirectional()
        .sync_create()
        .build();
    side_btn.set_active(settings.sidebar);

    // Empty state
    let empty = adw::StatusPage::builder()
        .icon_name(APP_ID)
        .title("Open a PDF")
        .description(
            "Read, fill forms, highlight, add notes, sign, merge and split.\n\
             Everything stays on this computer, and your original file is never changed.",
        )
        .build();
    let open_big = gtk::Button::builder()
        .label("Open PDF…")
        .halign(gtk::Align::Center)
        .action_name("win.open")
        .css_classes(["pill", "suggested-action"])
        .build();
    empty.set_child(Some(&open_big));

    let stack = gtk::Stack::new();
    stack.add_named(&empty, Some("empty"));
    let doc_view = adw::ToolbarView::new();
    doc_view.add_top_bar(&toolbar);
    doc_view.add_top_bar(&search_bar);
    doc_view.set_content(Some(&split));
    stack.add_named(&doc_view, Some("doc"));
    stack.set_visible_child_name("empty");

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&stack));
    let credit = gtk::Label::builder()
        .label(CREDIT)
        .css_classes(["pr-credit"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .margin_start(10)
        .margin_end(10)
        .build();
    tv.add_bottom_bar(&credit);
    toasts.set_child(Some(&tv));
    win.set_content(Some(&toasts));
    // Narrow windows (tiled, or a small laptop): the sidebar floats over the
    // page instead of squeezing it, and the zoom buttons step aside.
    match adw::BreakpointCondition::parse("max-width: 720sp") {
        Ok(c) => {
            let bp = adw::Breakpoint::new(c);
            bp.add_setter(&split, "collapsed", Some(&true.to_value()));
            bp.add_setter(&zoom_box, "visible", Some(&false.to_value()));
            win.add_breakpoint(bp);
        }
        Err(e) => eprintln!("phosphor-read: {e}"),
    }

    let app_state = Rc::new(App {
        win: win.clone(),
        toasts,
        settings: RefCell::new(settings),
        pdf: RefCell::new(None),
        themer,
        stack,
        search_btn: search_btn.clone(),
        title,
        split,
        model,
        list: list.clone(),
        scroller: scroller.clone(),
        thumbs_model,
        thumbs: thumbs.clone(),
        outline_box,
        outline_stack,
        outline_pages: RefCell::new(Vec::new()),
        banner,
        zoom_label,
        save_btn: save_btn.clone(),
        search_bar,
        search_entry: search_entry.clone(),
        search_label,
        tool_buttons: RefCell::new(tbs.clone()),
        scale: Cell::new(1.0),
        fit: Cell::new(true),
        slots: RefCell::new(Vec::new()),
        cache: RefCell::new(VecDeque::new()),
        thumb_cache: RefCell::new(HashMap::new()),
        generation: Cell::new(0),
        hits: RefCell::new(Vec::new()),
        cur_hit: Cell::new(None),
        search_gen: Cell::new(0),
        selection: RefCell::new(None),
        tool: Cell::new(Tool::Select),
        signature: RefCell::new(crate::dialogs::load_saved_signature()),
        undo: RefCell::new(Vec::new()),
        dirty: Cell::new(false),
        filled: Cell::new(false),
        pending: RefCell::new(Vec::new()),
        pending_on: Cell::new(false),
        thumb_pending: RefCell::new(VecDeque::new()),
        thumb_on: Cell::new(false),
        reveal_gen: Cell::new(0),
        field_gen: Cell::new(0),
        subtitle_on: Cell::new(false),
        proposal_open: Cell::new(false),
        bus: RefCell::new(None),
        me: RefCell::new(Weak::new()),
    });
    *app_state.me.borrow_mut() = Rc::downgrade(&app_state);
    save_btn.set_sensitive(false);

    // Tool buttons
    for (tool, b) in tbs {
        let w = Rc::downgrade(&app_state);
        b.connect_toggled(move |b| {
            if let (true, Some(a)) = (b.is_active(), w.upgrade()) {
                a.tool.set(tool);
                a.clear_selection();
                for s in a.slots.borrow().iter() {
                    a.dress_for_tool(s);
                }
                if tool == Tool::Sign && a.signature.borrow().is_none() {
                    crate::dialogs::draw_signature(&a);
                }
            }
        });
    }

    // Page factory
    {
        let w = Rc::downgrade(&app_state);
        factory.connect_setup(move |_, item| {
            let Some(a) = w.upgrade() else { return };
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let slot = a.new_slot();
            item.set_child(Some(&slot.overlay));
            item.set_activatable(false);
            item.set_focusable(false);
            unsafe { item.set_data("slot", slot) };
        });
    }
    {
        let w = Rc::downgrade(&app_state);
        factory.connect_bind(move |_, item| {
            let Some(a) = w.upgrade() else { return };
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(s) = item.item().and_downcast::<gtk::StringObject>() else {
                return;
            };
            let page: i32 = s.string().parse().unwrap_or(0);
            let slot: Rc<Slot> = unsafe { item.data::<Rc<Slot>>("slot").unwrap().as_ref().clone() };
            slot.page.set(page);
            a.layout_slot(&slot);
            a.slots.borrow_mut().push(slot);
        });
    }
    {
        let w = Rc::downgrade(&app_state);
        factory.connect_unbind(move |_, item| {
            let Some(a) = w.upgrade() else { return };
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            if let Some(slot) = unsafe { item.data::<Rc<Slot>>("slot") } {
                let slot = unsafe { slot.as_ref().clone() };
                a.slots.borrow_mut().retain(|s| !Rc::ptr_eq(s, &slot));
                slot.page.set(-1);
                while let Some(c) = slot.fixed.first_child() {
                    slot.fixed.remove(&c);
                }
            }
        });
    }

    // Thumbnail factory
    {
        tfactory.connect_setup(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
            b.set_margin_top(6);
            b.set_margin_bottom(6);
            let pic = gtk::Picture::builder()
                .halign(gtk::Align::Center)
                .can_shrink(false)
                .css_classes(["pr-thumb"])
                .build();
            let lbl = gtk::Label::builder()
                .css_classes(["caption", "dim-label", "pr-thumb-label"])
                .build();
            b.append(&pic);
            b.append(&lbl);
            item.set_child(Some(&b));
        });
        let w = Rc::downgrade(&app_state);
        tfactory.connect_bind(move |_, item| {
            let Some(a) = w.upgrade() else { return };
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(s) = item.item().and_downcast::<gtk::StringObject>() else {
                return;
            };
            let page: i32 = s.string().parse().unwrap_or(0);
            let b = item.child().and_downcast::<gtk::Box>().unwrap();
            let pic = b.first_child().and_downcast::<gtk::Picture>().unwrap();
            let lbl = b.last_child().and_downcast::<gtk::Label>().unwrap();
            a.show_thumb(page, &pic);
            lbl.set_label(&(page + 1).to_string());
        });
        let w = Rc::downgrade(&app_state);
        thumbs.connect_activate(move |_, pos| {
            if let Some(a) = w.upgrade() {
                a.go_to_page(pos as i32);
                if a.split.is_collapsed() {
                    a.split.set_show_sidebar(false);
                }
            }
        });
    }

    {
        let w = Rc::downgrade(&app_state);
        app_state.outline_box.connect_row_activated(move |_, row| {
            if let Some(a) = w.upgrade() {
                let p = a
                    .outline_pages
                    .borrow()
                    .get(row.index() as usize)
                    .copied()
                    .flatten();
                if let Some(p) = p {
                    a.go_to_page(p);
                    if a.split.is_collapsed() {
                        a.split.set_show_sidebar(false);
                    }
                }
            }
        });
    }

    // Scrolling updates the page indicator; resizing refits the width.
    {
        let w = Rc::downgrade(&app_state);
        scroller.vadjustment().connect_value_changed(move |_| {
            if let Some(a) = w.upgrade() {
                a.update_subtitle_soon();
            }
        });
        let w = Rc::downgrade(&app_state);
        scroller.hadjustment().connect_page_size_notify(move |_| {
            if let Some(a) = w.upgrade()
                && a.fit.get()
            {
                a.apply_fit();
            }
        });
    }

    // Search
    {
        let w = Rc::downgrade(&app_state);
        search_entry.connect_search_changed(move |e| {
            if let Some(a) = w.upgrade() {
                a.start_search(e.text().to_string());
            }
        });
        let w = Rc::downgrade(&app_state);
        search_entry.connect_activate(move |_| {
            if let Some(a) = w.upgrade() {
                a.step_hit(1);
            }
        });
        let w = Rc::downgrade(&app_state);
        search_entry.connect_next_match(move |_| {
            if let Some(a) = w.upgrade() {
                a.step_hit(1);
            }
        });
        let w = Rc::downgrade(&app_state);
        search_entry.connect_previous_match(move |_| {
            if let Some(a) = w.upgrade() {
                a.step_hit(-1);
            }
        });
        let w = Rc::downgrade(&app_state);
        next_b.connect_clicked(move |_| {
            if let Some(a) = w.upgrade() {
                a.step_hit(1);
            }
        });
        let w = Rc::downgrade(&app_state);
        prev_b.connect_clicked(move |_| {
            if let Some(a) = w.upgrade() {
                a.step_hit(-1);
            }
        });
        let w = Rc::downgrade(&app_state);
        search_entry.connect_stop_search(move |_| {
            if let Some(a) = w.upgrade() {
                a.search_bar.set_search_mode(false);
            }
        });
    }

    // Drag and drop a PDF onto the window
    {
        let drop = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        let w = Rc::downgrade(&app_state);
        drop.connect_drop(move |_, v, _, _| {
            if let (Some(a), Ok(f)) = (w.upgrade(), v.get::<gio::File>())
                && let Some(p) = f.path()
            {
                a.request_open(p);
                return true;
            }
            false
        });
        win.add_controller(drop);
    }

    // Closing with unsaved changes
    {
        let w = Rc::downgrade(&app_state);
        win.connect_close_request(move |_| {
            let Some(a) = w.upgrade() else {
                return glib::Propagation::Proceed;
            };
            {
                let mut s = a.settings.borrow_mut();
                s.sidebar = a.split.shows_sidebar();
                s.save();
            }
            if a.dirty.get() {
                let a2 = a.clone();
                a.confirm_discard(move || {
                    a2.set_dirty(false);
                    a2.win.close();
                });
                glib::Propagation::Stop
            } else {
                *a.bus.borrow_mut() = None;
                glib::Propagation::Proceed
            }
        });
    }

    // Keys that act on the page when no text box wants them.
    {
        let keys = gtk::EventControllerKey::new();
        let w = Rc::downgrade(&app_state);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(a) = w.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if a.page_key(key, mods) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        // First in line: the list and its form boxes would otherwise swallow
        // Page Down. page_key() leaves alone what a focused box needs.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        win.add_controller(keys);
        let wheel = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(&app_state);
        wheel.connect_scroll(move |c, _, dy| {
            let ctrl = c
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            match w.upgrade() {
                Some(a) if ctrl && dy != 0.0 => {
                    a.zoom_by(if dy < 0.0 { 1.1 } else { 1.0 / 1.1 });
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        scroller.add_controller(wheel);
    }

    install_actions(&app_state, &night_btn);
    if app_state.settings.borrow().bus {
        crate::dialogs::start_bus(&app_state);
    }
    win.present();
    if let Some(f) = file {
        app_state.request_open(f);
    }
    app_state
}

fn install_actions(a: &Rc<App>, night_btn: &gtk::ToggleButton) {
    let win = &a.win;
    let add = |name: &str, f: WinAction| {
        let act = gio::SimpleAction::new(name, None);
        let w = Rc::downgrade(a);
        act.connect_activate(move |_, _| {
            if let Some(a) = w.upgrade() {
                f(&a);
            }
        });
        win.add_action(&act);
    };
    add("open", Box::new(|a| a.choose_open()));
    add("save", Box::new(|a| a.choose_save()));
    add(
        "undo",
        Box::new(|a| {
            // While typing in a box, Ctrl+Z belongs to the text.
            match gtk::prelude::GtkWindowExt::focus(&a.win) {
                Some(f) if f.is::<gtk::Text>() || f.is::<gtk::TextView>() => {
                    let _ = f.activate_action("text.undo", None);
                }
                _ => a.undo_last(),
            }
        }),
    );
    add("zoom-in", Box::new(|a| a.zoom_by(1.2)));
    add("zoom-out", Box::new(|a| a.zoom_by(1.0 / 1.2)));
    add(
        "zoom-fit",
        Box::new(|a| {
            a.fit.set(true);
            a.apply_fit();
        }),
    );
    add(
        "search",
        Box::new(|a| {
            if a.pdf.borrow().is_some() {
                a.search_bar.set_search_mode(true);
                a.search_entry.grab_focus();
            }
        }),
    );
    add(
        "sidebar",
        Box::new(|a| a.split.set_show_sidebar(!a.split.shows_sidebar())),
    );
    add("page-tools", Box::new(crate::dialogs::page_tools));
    add("draw-signature", Box::new(crate::dialogs::draw_signature));
    add("profiles", Box::new(crate::dialogs::profiles));
    add("fill-profile", Box::new(crate::dialogs::fill_from_profile));
    add("save-profile", Box::new(crate::dialogs::save_to_profile));
    add("link", Box::new(crate::dialogs::link));
    add("about", Box::new(crate::dialogs::about));
    add("shortcuts", Box::new(crate::dialogs::shortcuts));
    for (i, (tool, _)) in a.tool_buttons.borrow().iter().enumerate() {
        let t = *tool;
        add(&format!("tool-{i}"), Box::new(move |a| a.set_tool(t)));
    }

    let night = gio::SimpleAction::new_stateful(
        "night",
        None,
        &a.settings.borrow().night_page.to_variant(),
    );
    let w = Rc::downgrade(a);
    night.connect_activate(move |act, _| {
        let Some(a) = w.upgrade() else { return };
        let on = !act.state().and_then(|v| v.get::<bool>()).unwrap_or(false);
        act.set_state(&on.to_variant());
        {
            let mut s = a.settings.borrow_mut();
            s.night_page = on;
            s.save();
        }
        a.redraw_all();
        a.refresh_fields();
        a.refresh_thumbs();
    });
    win.add_action(&night);

    let sys_look = gio::SimpleAction::new_stateful(
        "system-look",
        None,
        &(a.settings.borrow().look == "system").to_variant(),
    );
    let w = Rc::downgrade(a);
    sys_look.connect_activate(move |act, _| {
        let Some(a) = w.upgrade() else { return };
        let on = !act.state().and_then(|v| v.get::<bool>()).unwrap_or(false);
        act.set_state(&on.to_variant());
        let look = if on {
            Look::System
        } else {
            Look::PhosphorModern
        };
        a.themer.apply(look);
        let mut s = a.settings.borrow_mut();
        s.look = look.id().into();
        s.save();
    });
    win.add_action(&sys_look);
    night_btn.set_active(a.settings.borrow().night_page);

    if let Some(app) = win.application() {
        for (act, keys) in [
            ("win.open", &["<Control>o"][..]),
            ("win.save", &["<Control>s"]),
            ("win.undo", &["<Control>z"]),
            (
                "win.zoom-in",
                &["<Control>equal", "<Control>plus", "<Control>KP_Add"],
            ),
            ("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]),
            ("win.zoom-fit", &["<Control>0"]),
            ("win.search", &["<Control>f"]),
            ("win.sidebar", &["F9"]),
            ("win.night", &["<Control><Shift>n"]),
            ("win.page-tools", &["<Control>p"]),
            ("win.tool-0", &["<Alt>1"]),
            ("win.tool-1", &["<Alt>2"]),
            ("win.tool-2", &["<Alt>3"]),
            ("win.tool-3", &["<Alt>4"]),
            ("window.close", &["<Control>w", "<Control>q"]),
        ] {
            app.set_accels_for_action(act, keys);
        }
    }
}

impl App {
    pub fn rc(&self) -> Rc<App> {
        self.me.borrow().upgrade().expect("app alive")
    }

    pub fn night(&self) -> bool {
        self.settings.borrow().night_page
    }

    pub fn toast(&self, text: &str) {
        self.toasts.add_toast(
            adw::Toast::builder()
                .title(glib::markup_escape_text(text))
                .timeout(4)
                .build(),
        );
    }

    pub fn set_tool(&self, t: Tool) {
        for (tool, b) in self.tool_buttons.borrow().iter() {
            if *tool == t {
                b.set_active(true);
            }
        }
    }

    // ---------- opening and saving ----------

    pub fn choose_open(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("PDF documents"));
        filter.add_mime_type("application/pdf");
        filter.add_suffix("pdf");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let d = gtk::FileDialog::builder()
            .title("Open PDF")
            .filters(&filters)
            .default_filter(&filter)
            .modal(true)
            .build();
        let a = self.rc();
        d.open(Some(&self.win), gio::Cancellable::NONE, move |r| {
            if let Ok(f) = r
                && let Some(p) = f.path()
            {
                a.request_open(p);
            }
        });
    }

    /// Open, asking about unsaved changes first.
    pub fn request_open(&self, path: PathBuf) {
        if self.dirty.get() {
            let a = self.rc();
            self.confirm_discard(move || a.open_path(&path, None));
        } else {
            self.open_path(&path, None);
        }
    }

    pub fn open_path(&self, path: &Path, password: Option<String>) {
        match Pdf::open(path, password.as_deref()) {
            Ok(doc) => self.set_doc(doc),
            Err(pdf::OpenError::NeedsPassword) | Err(pdf::OpenError::WrongPassword) => {
                let wrong = password.is_some();
                self.ask_password(path.to_path_buf(), wrong);
            }
            Err(e) => {
                let d = adw::AlertDialog::new(Some("Couldn't Open"), Some(&e.to_string()));
                d.add_response("ok", "OK");
                d.present(Some(&self.win));
            }
        }
    }

    fn ask_password(&self, path: PathBuf, wrong: bool) {
        let d = adw::AlertDialog::new(
            Some("Password Needed"),
            Some(if wrong {
                "That password didn't unlock it. Try again."
            } else {
                "This PDF is locked. Type its password to open it. The password is kept only while the file is open."
            }),
        );
        let e = gtk::PasswordEntry::builder()
            .show_peek_icon(true)
            .activates_default(true)
            .build();
        d.set_extra_child(Some(&e));
        d.add_response("cancel", "Cancel");
        d.add_response("open", "Unlock");
        d.set_default_response(Some("open"));
        d.set_response_appearance("open", adw::ResponseAppearance::Suggested);
        let a = self.rc();
        d.connect_response(None, move |_, r| {
            if r == "open" {
                a.open_path(&path, Some(e.text().to_string()));
            }
        });
        d.present(Some(&self.win));
    }

    fn set_doc(&self, doc: Pdf) {
        let n = doc.n_pages();
        let title = doc.title();
        let file_name = doc.file_name();
        // Forms that carry XFA beside normal fields (IRS forms do) fill fine;
        // only the ones with nothing but XFA are out of reach.
        let xfa_only = doc.has_xfa && doc.fields().is_empty();
        let signed = doc.is_signed;
        let outline = doc.outline();
        *self.pdf.borrow_mut() = Some(doc);
        self.cache.borrow_mut().clear();
        self.thumb_cache.borrow_mut().clear();
        self.generation.set(self.generation.get() + 1);
        self.hits.borrow_mut().clear();
        self.cur_hit.set(None);
        self.undo.borrow_mut().clear();
        self.filled.set(false);
        self.pending.borrow_mut().clear();
        self.thumb_pending.borrow_mut().clear();
        self.search_btn.set_sensitive(true);
        *self.selection.borrow_mut() = None;
        self.set_dirty(false);
        self.title.set_title(&title);
        self.title.set_tooltip_text(Some(&file_name));
        self.win
            .set_title(Some(&format!("{title} — Phosphor Read")));
        let items: Vec<String> = (0..n).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = items.iter().map(String::as_str).collect();
        self.thumbs_model
            .splice(0, self.thumbs_model.n_items(), &refs);
        self.stack.set_visible_child_name("doc");
        self.fit.set(true);
        self.scale.set(1.0);
        self.model.splice(0, self.model.n_items(), &refs);
        self.apply_fit();
        self.reveal(0, 0.0, 0.0);
        // Outline
        while let Some(c) = self.outline_box.first_child() {
            self.outline_box.remove(&c);
        }
        for e in &outline {
            let l = gtk::Label::builder()
                .label(&e.title)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .tooltip_text(&e.title)
                .margin_start(6 + 14 * e.depth as i32)
                .build();
            let row = gtk::ListBoxRow::builder()
                .child(&l)
                .activatable(e.page.is_some())
                .build();
            self.outline_box.append(&row);
        }
        *self.outline_pages.borrow_mut() = outline.iter().map(|e| e.page).collect();
        self.outline_stack
            .set_visible_child_name(if outline.is_empty() { "empty" } else { "list" });
        // XFA: say it plainly.
        if signed {
            self.banner.set_title(
                "This PDF has a digital signature. You can still mark up a copy, but other apps will \
                 show that copy as changed after signing.",
            );
            self.banner.set_revealed(true);
        } else if xfa_only {
            self.banner.set_title(
                "This form uses XFA only, which Phosphor Read can't fill. \
                 Ask the sender for a standard PDF form.",
            );
            self.banner.set_revealed(true);
        } else {
            self.banner.set_revealed(false);
        }
        if !self.search_entry.text().is_empty() {
            self.start_search(self.search_entry.text().to_string());
        }
        self.update_subtitle();
    }

    pub fn set_dirty(&self, d: bool) {
        self.dirty.set(d);
        self.save_btn.set_sensitive(d);
    }

    pub fn confirm_discard(&self, then: impl Fn() + 'static) {
        let d = adw::AlertDialog::new(
            Some("Save a Copy First?"),
            Some(
                "You have filled fields or marks that aren't saved yet. Your original file stays as it is either way.",
            ),
        );
        d.add_response("cancel", "Cancel");
        d.add_response("discard", "Discard Changes");
        d.add_response("save", "Save Copy…");
        d.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        d.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("save"));
        d.set_close_response("cancel");
        let a = self.rc();
        let then = Rc::new(then);
        d.connect_response(None, move |_, r| match r {
            "discard" => then(),
            "save" => {
                let then = then.clone();
                a.save_then(move || then());
            }
            _ => {}
        });
        d.present(Some(&self.win));
    }

    pub fn choose_save(&self) {
        self.save_then(|| {});
    }

    fn save_then(&self, then: impl Fn() + 'static) {
        let (orig, tag) = {
            let b = self.pdf.borrow();
            let Some(p) = b.as_ref() else { return };
            let signed = self
                .undo
                .borrow()
                .iter()
                .any(|u| matches!(u, Undo::Annot { what, .. } if *what == "signature"));
            let tag = if signed {
                "signed"
            } else if self.filled.get() {
                "filled"
            } else {
                "annotated"
            };
            (p.path.clone(), tag)
        };
        let suggested = pdf::suggested_copy_path(&orig, tag);
        let d = gtk::FileDialog::builder()
            .title("Save a Copy")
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
        let a = self.rc();
        d.save(Some(&self.win), gio::Cancellable::NONE, move |r| {
            let Ok(f) = r else { return };
            let Some(dest) = f.path() else { return };
            let picked = dest.clone();
            let dest = pdf::with_pdf_suffix(dest);
            if dest != picked && dest.exists() {
                // The file dialog only asked about the name as typed.
                a.toast("A file with that name and .pdf already exists. Pick another name.");
                return;
            }
            let res = a.pdf.borrow().as_ref().map(|p| p.save_copy(&dest));
            match res {
                Some(Ok(())) => {
                    a.set_dirty(false);
                    let name = dest
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let t = adw::Toast::builder()
                        .title(glib::markup_escape_text(&format!("Saved {name}")))
                        .button_label("Open")
                        .timeout(6)
                        .build();
                    let a2 = a.clone();
                    let dest2 = dest.clone();
                    t.connect_button_clicked(move |_| a2.request_open(dest2.clone()));
                    a.toasts.add_toast(t);
                    then();
                }
                Some(Err(e)) => {
                    let d = adw::AlertDialog::new(Some("Not Saved"), Some(&e));
                    d.add_response("ok", "OK");
                    d.present(Some(&a.win));
                }
                None => {}
            }
        });
    }

    // ---------- layout and drawing ----------

    fn new_slot(&self) -> Rc<Slot> {
        let da = gtk::DrawingArea::new();
        let fixed = gtk::Fixed::new();
        let overlay = gtk::Overlay::builder()
            .child(&da)
            .halign(gtk::Align::Center)
            .css_classes(["pr-page"])
            .build();
        overlay.add_overlay(&fixed);
        let slot = Rc::new(Slot {
            page: Cell::new(-1),
            overlay: overlay.clone(),
            da: da.clone(),
            fixed,
            band: Cell::new(None),
        });
        {
            let w = self.me.borrow().clone();
            let s = Rc::downgrade(&slot);
            da.set_draw_func(move |_, cr, _, _| {
                if let (Some(a), Some(s)) = (w.upgrade(), s.upgrade()) {
                    a.draw_slot(&s, cr);
                }
            });
        }
        // Drag: select, highlight, sign (on the overlay so it sees drags that
        // start over empty parts of the form layer).
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        {
            let w = self.me.borrow().clone();
            let s = Rc::downgrade(&slot);
            drag.connect_drag_begin(move |_, x, y| {
                if let (Some(_a), Some(s)) = (w.upgrade(), s.upgrade()) {
                    s.band.set(Some((x, y, x, y)));
                }
            });
        }
        {
            let s = Rc::downgrade(&slot);
            drag.connect_drag_update(move |g, dx, dy| {
                if let (Some(s), Some((x, y))) = (s.upgrade(), g.start_point()) {
                    s.band.set(Some((x, y, x + dx, y + dy)));
                    s.da.queue_draw();
                }
            });
        }
        {
            let w = self.me.borrow().clone();
            let s = Rc::downgrade(&slot);
            drag.connect_drag_end(move |g, dx, dy| {
                if let (Some(a), Some(s), Some((x, y))) =
                    (w.upgrade(), s.upgrade(), g.start_point())
                {
                    s.band.set(None);
                    a.finish_gesture(&s, x, y, x + dx, y + dy);
                    s.da.queue_draw();
                }
            });
        }
        overlay.add_controller(drag);
        slot
    }

    /// Form boxes take clicks only with the Select tool; the other tools need to
    /// reach the page under them (signing often means signing over a field).
    fn dress_for_tool(&self, slot: &Slot) {
        let t = self.tool.get();
        slot.fixed.set_can_target(t == Tool::Select);
        slot.overlay.set_cursor_from_name(match t {
            Tool::Select => None,
            Tool::Highlight => Some("text"),
            Tool::Note | Tool::Sign => Some("crosshair"),
        });
    }

    fn layout_slot(&self, slot: &Slot) {
        self.dress_for_tool(slot);
        let page = slot.page.get();
        let Some((w, h)) = self.pdf.borrow().as_ref().map(|p| p.size(page)) else {
            return;
        };
        let s = self.scale.get();
        slot.da.set_content_width((w * s).round() as i32);
        slot.da.set_content_height((h * s).round() as i32);
        slot.da.queue_draw();
        self.populate_fields(slot);
    }

    fn draw_slot(&self, slot: &Slot, cr: &cairo::Context) {
        let page = slot.page.get();
        if page < 0 {
            return;
        }
        let scale = self.scale.get();
        let dpr = slot.da.scale_factor() as f64;
        let night = self.night();
        let (surf, fresh) = self.best_render(page, scale * dpr, night);
        if !fresh {
            self.want_render(page);
        }
        match surf {
            Some(surf) => {
                // An older or capped picture is stretched to fit until the
                // right one is ready.
                let (w, h) = (slot.da.width() as f64, slot.da.height() as f64);
                cr.save().ok();
                cr.scale(w / surf.width() as f64, h / surf.height() as f64);
                let _ = cr.set_source_surface(&surf, 0.0, 0.0);
                let _ = cr.paint();
                cr.restore().ok();
            }
            None => {
                if night {
                    cr.set_source_rgb(
                        0x11 as f64 / 255.0,
                        0x13 as f64 / 255.0,
                        0x18 as f64 / 255.0,
                    );
                } else {
                    cr.set_source_rgb(1.0, 1.0, 1.0);
                }
                let _ = cr.paint();
            }
        }
        // Search hits: thin green outline; the current one is filled.
        let cur = self.cur_hit.get();
        for (i, (p, r)) in self.hits.borrow().iter().enumerate() {
            if *p != page {
                continue;
            }
            cr.rectangle(
                r.x * scale - 1.0,
                r.y * scale - 1.0,
                r.w * scale + 2.0,
                r.h * scale + 2.0,
            );
            if Some(i) == cur {
                cr.set_source_rgba(0.29, 0.87, 0.5, 0.40);
                let _ = cr.fill_preserve();
            }
            cr.set_source_rgba(0.29, 0.87, 0.5, 0.95);
            cr.set_line_width(1.5);
            let _ = cr.stroke();
        }
        // Text selection
        if let Some((p, boxes, _)) = &*self.selection.borrow()
            && *p == page
        {
            cr.set_source_rgba(0.54, 0.71, 1.0, 0.35);
            for r in boxes {
                cr.rectangle(r.x * scale, r.y * scale, r.w * scale, r.h * scale);
            }
            let _ = cr.fill();
        }
        // Live drag band
        if let Some((x1, y1, x2, y2)) = slot.band.get() {
            let r = PtRect::from_corners(x1, y1, x2, y2);
            cr.rectangle(r.x, r.y, r.w, r.h);
            cr.set_source_rgba(0.54, 0.71, 1.0, 0.12);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(0.54, 0.71, 1.0, 0.8);
            cr.set_line_width(1.0);
            cr.set_dash(&[4.0, 3.0], 0.0);
            let _ = cr.stroke();
        }
    }

    /// The best picture of a page we already have, and whether it's current.
    fn best_render(
        &self,
        page: i32,
        dscale: f64,
        night: bool,
    ) -> (Option<cairo::ImageSurface>, bool) {
        let key = (dscale * 1000.0).round() as i64;
        let gen_now = self.generation.get();
        let c = self.cache.borrow();
        match c.iter().find(|e| e.0 == page && e.2 == night) {
            Some(e) => (Some(e.4.clone()), e.1 == key && e.3 == gen_now),
            None => (None, false),
        }
    }

    /// Queue a page for drawing. One page is drawn per idle turn, visible ones
    /// first, so scrolling and typing stay responsive on heavy scans.
    fn want_render(&self, page: i32) {
        {
            let mut p = self.pending.borrow_mut();
            if !p.contains(&page) {
                p.push(page);
            }
        }
        if self.pending_on.replace(true) {
            return;
        }
        let w = self.me.borrow().clone();
        glib::idle_add_local(move || match w.upgrade() {
            Some(a) if a.render_next() => glib::ControlFlow::Continue,
            Some(a) => {
                a.pending_on.set(false);
                glib::ControlFlow::Break
            }
            None => glib::ControlFlow::Break,
        });
    }

    fn render_next(&self) -> bool {
        let vh = self.scroller.vadjustment().page_size();
        let slot = {
            let slots = self.slots.borrow();
            let mut pending = self.pending.borrow_mut();
            // Pages scrolled out of reach meanwhile don't need drawing.
            pending.retain(|p| slots.iter().any(|s| s.page.get() == *p));
            let on_screen = |p: &i32| {
                self.slot_span(*p)
                    .is_some_and(|(y, h)| y < vh && y + h > 0.0)
            };
            let Some(i) = pending
                .iter()
                .position(on_screen)
                .or(if pending.is_empty() { None } else { Some(0) })
            else {
                return false;
            };
            let page = pending.remove(i);
            slots.iter().find(|s| s.page.get() == page).cloned()
        };
        let Some(slot) = slot else { return true };
        let page = slot.page.get();
        let night = self.night();
        let dscale = self.scale.get() * slot.da.scale_factor() as f64;
        let key = (dscale * 1000.0).round() as i64;
        let surf = self
            .pdf
            .borrow()
            .as_ref()
            .and_then(|p| p.render(page, dscale, night));
        if let Some(surf) = surf {
            let mut c = self.cache.borrow_mut();
            c.retain(|e| !(e.0 == page && e.2 == night));
            c.push_front((page, key, night, self.generation.get(), surf));
            let bytes = |c: &RenderCache| -> usize {
                c.iter()
                    .map(|e| e.4.stride() as usize * e.4.height() as usize)
                    .sum()
            };
            while c.len() > CACHE_PAGES || (c.len() > 2 && bytes(&c) > CACHE_BYTES) {
                c.pop_back();
            }
            drop(c);
            slot.da.queue_draw();
        }
        true
    }

    /// Put a page's thumbnail in `pic`, now if it's ready, otherwise soon.
    fn show_thumb(&self, page: i32, pic: &gtk::Picture) {
        let (w, h) = match self.pdf.borrow().as_ref() {
            Some(p) => p.size(page),
            None => return,
        };
        pic.set_widget_name(&format!("thumb-{page}"));
        pic.set_size_request(
            THUMB_W as i32,
            (THUMB_W * h / w).round().clamp(20.0, 400.0) as i32,
        );
        let key = (page, self.night(), self.generation.get());
        if let Some(t) = self.thumb_cache.borrow().get(&key) {
            pic.set_paintable(Some(t));
            return;
        }
        pic.set_paintable(gdk::Paintable::NONE);
        self.thumb_pending
            .borrow_mut()
            .push_back((page, pic.downgrade()));
        if self.thumb_on.replace(true) {
            return;
        }
        let w = self.me.borrow().clone();
        // After page drawing: the page you're reading comes first.
        glib::idle_add_local_full(glib::Priority::LOW, move || match w.upgrade() {
            Some(a) if a.thumb_next() => glib::ControlFlow::Continue,
            Some(a) => {
                a.thumb_on.set(false);
                glib::ControlFlow::Break
            }
            None => glib::ControlFlow::Break,
        });
    }

    fn thumb_next(&self) -> bool {
        let Some((page, pic)) = self.thumb_pending.borrow_mut().pop_front() else {
            return false;
        };
        let Some(pic) = pic.upgrade() else {
            return true;
        };
        // The row may have been reused for another page while this one waited.
        if pic.widget_name() != format!("thumb-{page}") {
            return true;
        }
        let key = (page, self.night(), self.generation.get());
        let cached = self.thumb_cache.borrow().get(&key).cloned();
        let tex = cached.or_else(|| {
            let pdfb = self.pdf.borrow();
            let p = pdfb.as_ref()?;
            let scale = THUMB_W / p.size(page).0 * self.win.scale_factor() as f64;
            surface_to_texture(&mut p.render(page, scale, key.1)?)
        });
        if let Some(tex) = tex {
            pic.set_paintable(Some(&tex));
            let mut c = self.thumb_cache.borrow_mut();
            if c.len() >= MAX_THUMBS {
                c.clear();
            }
            c.insert(key, tex);
        }
        true
    }

    pub fn redraw_all(&self) {
        for s in self.slots.borrow().iter() {
            s.da.queue_draw();
        }
    }

    pub fn refresh_thumbs(&self) {
        let n = self.thumbs_model.n_items();
        let items: Vec<String> = (0..n).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = items.iter().map(String::as_str).collect();
        self.thumbs_model.splice(0, n, &refs);
    }

    /// Page content changed (fields, annotations): drop cached renders.
    pub fn invalidate(&self) {
        self.generation.set(self.generation.get() + 1);
        self.redraw_all();
    }

    fn set_scale(&self, s: f64) {
        let s = s.clamp(MIN_ZOOM, MAX_ZOOM);
        if (s - self.scale.get()).abs() < 1e-3 {
            return;
        }
        // Keep whatever is in the middle of the view in the middle.
        let vh = self.scroller.vadjustment().page_size();
        let page = self.page_at(vh / 2.0);
        let into = self
            .slot_span(page)
            .map(|(y, h)| ((vh / 2.0 - y) / h.max(1.0)).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        self.scale.set(s);
        self.zoom_label
            .set_label(&format!("{}%", (s * 100.0).round()));
        for slot in self.slots.borrow().iter() {
            self.layout_slot(slot);
        }
        let page_h = self
            .pdf
            .borrow()
            .as_ref()
            .map(|p| p.size(page).1)
            .unwrap_or(0.0);
        self.reveal(page, into * page_h, 0.5);
    }

    /// Where a page sits in the view right now: (top, height) in pixels, if the
    /// list has it on hand.
    fn slot_span(&self, page: i32) -> Option<(f64, f64)> {
        let slots = self.slots.borrow();
        // The list keeps rows in reserve; those report positions they used to have.
        let s = slots
            .iter()
            .find(|s| s.page.get() == page && s.overlay.is_mapped())?;
        let b = s.overlay.compute_bounds(&self.scroller)?;
        (b.height() > 1.0).then(|| (b.y() as f64, b.height() as f64))
    }

    /// Bring a spot on a page (points from its top) to a height in the view
    /// (0 = top, 0.5 = middle).
    ///
    /// The list only knows the real position of rows it has built, so this asks
    /// it to go there, waits for the row, then corrects for a few frames.
    fn reveal(&self, page: i32, y_pt: f64, align: f64) {
        let me = self.reveal_gen.get() + 1;
        self.reveal_gen.set(me);
        self.list
            .scroll_to(page.max(0) as u32, gtk::ListScrollFlags::NONE, None);
        let w = self.me.borrow().clone();
        let frames = Cell::new(0);
        self.scroller.add_tick_callback(move |_, _| {
            let Some(a) = w.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let n = frames.get();
            frames.set(n + 1);
            if a.reveal_gen.get() != me || n > 12 {
                return glib::ControlFlow::Break;
            }
            // Frame 0 is the scroll_to itself settling.
            if n == 0 {
                return glib::ControlFlow::Continue;
            }
            match a.slot_span(page) {
                Some((top, _)) => {
                    let adj = a.scroller.vadjustment();
                    let margin = if align == 0.0 { 10.0 } else { 0.0 };
                    let off = top + y_pt * a.scale.get() - adj.page_size() * align - margin;
                    let before = adj.value();
                    if off.abs() > 1.0 {
                        adj.set_value(before + off);
                    }
                    // Done once it sits right, or can't go further.
                    if n >= 3 && (off.abs() <= 1.0 || (adj.value() - before).abs() < 0.5) {
                        a.update_subtitle();
                        return glib::ControlFlow::Break;
                    }
                }
                None => a
                    .list
                    .scroll_to(page.max(0) as u32, gtk::ListScrollFlags::NONE, None),
            }
            glib::ControlFlow::Continue
        });
    }

    /// Scrolling keys, and Ctrl+C for selected text. True if the key was used.
    fn page_key(&self, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        if self.pdf.borrow().is_none() || self.win.visible_dialog().is_some() {
            return false;
        }
        let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
        let focus = gtk::prelude::GtkWindowExt::focus(&self.win);
        let typing = focus
            .as_ref()
            .is_some_and(|f| f.is::<gtk::Text>() || f.is::<gtk::TextView>());
        // An open menu or list keeps all its keys.
        if focus
            .as_ref()
            .is_some_and(|f| f.ancestor(gtk::Popover::static_type()).is_some())
        {
            return false;
        }
        let paging = matches!(
            key,
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down | gdk::Key::Page_Up | gdk::Key::KP_Page_Up
        );
        let arrow = matches!(key, gdk::Key::Up | gdk::Key::Down);
        let idle = focus
            .as_ref()
            .is_none_or(|f| f.is::<gtk::ListView>() || f.is::<gtk::ScrolledWindow>());
        if (typing && !paging) || (arrow && !idle) {
            return false;
        }
        if ctrl && matches!(key, gdk::Key::c | gdk::Key::C) {
            return self.copy_selection();
        }
        let adj = self.scroller.vadjustment();
        let step = |d: f64| {
            self.reveal_gen.set(self.reveal_gen.get() + 1);
            adj.set_value(adj.value() + d);
        };
        let last = self
            .pdf
            .borrow()
            .as_ref()
            .map(|p| p.n_pages() - 1)
            .unwrap_or(0);
        match key {
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => step(adj.page_size() * 0.9),
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => step(-adj.page_size() * 0.9),
            gdk::Key::Down if !ctrl => step(60.0),
            gdk::Key::Up if !ctrl => step(-60.0),
            gdk::Key::Home | gdk::Key::KP_Home => self.go_to_page(0),
            gdk::Key::End | gdk::Key::KP_End => {
                let h = self
                    .pdf
                    .borrow()
                    .as_ref()
                    .map(|p| p.size(last).1)
                    .unwrap_or(0.0);
                self.reveal(last, h, 1.0);
            }
            _ => return false,
        }
        true
    }

    fn copy_selection(&self) -> bool {
        match self.selected_text() {
            Some(t) => {
                self.win.clipboard().set_text(&t);
                self.toast("Copied");
                true
            }
            None => false,
        }
    }

    pub fn zoom_by(&self, f: f64) {
        if self.pdf.borrow().is_none() {
            return;
        }
        self.fit.set(false);
        self.set_scale(self.scale.get() * f);
    }

    fn apply_fit(&self) {
        let Some(maxw) = self.pdf.borrow().as_ref().map(|p| p.max_width()) else {
            return;
        };
        let avail = self.scroller.hadjustment().page_size();
        if avail < 50.0 {
            return;
        }
        let s = ((avail - 40.0) / maxw).clamp(MIN_ZOOM, 2.0);
        if (s - self.scale.get()).abs() < 1e-3 {
            self.zoom_label
                .set_label(&format!("{}%", (s * 100.0).round()));
            return;
        }
        self.set_scale(s);
    }

    /// The page nearest the top third of the view.
    pub fn current_page(&self) -> i32 {
        self.page_at(self.scroller.vadjustment().page_size() / 3.0)
    }

    /// The page at a height in the view, measured from where pages really are
    /// (adding up page sizes drifts, because the list estimates rows it hasn't
    /// built yet).
    fn page_at(&self, y: f64) -> i32 {
        let mut best = (f64::MAX, 0);
        for s in self.slots.borrow().iter() {
            if !s.overlay.is_mapped() {
                continue;
            }
            let Some(b) = s.overlay.compute_bounds(&self.scroller) else {
                continue;
            };
            let (top, h) = (b.y() as f64, b.height() as f64);
            if h < 2.0 {
                continue;
            }
            let away = if y < top {
                top - y
            } else if y > top + h {
                y - top - h
            } else {
                0.0
            };
            if away < best.0 {
                best = (away, s.page.get());
            }
        }
        best.1.max(0)
    }

    /// The adjustment changes before the pages have moved, so wait a moment and
    /// then read where they are.
    fn update_subtitle_soon(&self) {
        if self.subtitle_on.replace(true) {
            return;
        }
        let w = self.me.borrow().clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || {
            if let Some(a) = w.upgrade() {
                a.subtitle_on.set(false);
                a.update_subtitle();
            }
        });
    }

    fn update_subtitle(&self) {
        let n = self.pdf.borrow().as_ref().map(|p| p.n_pages()).unwrap_or(0);
        if n == 0 {
            self.title.set_subtitle("");
            return;
        }
        let c = self.current_page();
        self.title.set_subtitle(&format!("Page {} of {n}", c + 1));
        let sel = self.thumbs.model().and_downcast::<gtk::SingleSelection>();
        if let Some(sel) = sel
            && sel.selected() != c as u32
        {
            sel.set_selected(c as u32);
            // Keep the thumbnail strip on the page being read.
            self.thumbs
                .scroll_to(c as u32, gtk::ListScrollFlags::NONE, None);
        }
    }

    pub fn go_to_page(&self, page: i32) {
        self.reveal(page, 0.0, 0.0);
    }

    // ---------- form fields ----------

    fn populate_fields(&self, slot: &Slot) {
        while let Some(c) = slot.fixed.first_child() {
            slot.fixed.remove(&c);
        }
        let page = slot.page.get();
        let fields = match self.pdf.borrow().as_ref() {
            Some(p) => p.page_fields(page),
            None => return,
        };
        let s = self.scale.get();
        let night = self.night();
        for f in fields {
            let Some(w) = self.field_widget(&f, s, night) else {
                continue;
            };
            let wpx = (f.rect.w * s).max(8.0);
            let hpx = (f.rect.h * s).max(8.0);
            w.set_size_request(wpx as i32, hpx as i32);
            w.set_tooltip_text(Some(&f.label));
            if f.read_only {
                w.set_sensitive(false);
            }
            slot.fixed.put(&w, f.rect.x * s, f.rect.y * s);
        }
    }

    pub fn refresh_fields(&self) {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.win);
        for slot in self.slots.borrow().iter() {
            // Rebuilding a page's boxes would drop the keyboard focus; put it
            // back on the same box.
            let at = focus
                .as_ref()
                .filter(|f| f.is_ancestor(&slot.fixed))
                .and_then(|f| {
                    children(&slot.fixed)
                        .iter()
                        .position(|c| f == c || f.is_ancestor(c))
                });
            self.populate_fields(slot);
            if let Some(c) = at.and_then(|i| children(&slot.fixed).get(i).cloned()) {
                c.grab_focus();
            }
        }
    }

    fn field_widget(&self, f: &FieldInfo, s: f64, night: bool) -> Option<gtk::Widget> {
        let id = f.id;
        let page = f.page;
        let w = self.me.borrow().clone();
        let commit = move |value: String| {
            if let Some(a) = w.upgrade() {
                let r = a.pdf.borrow().as_ref().map(|p| p.set_field(id, &value));
                if let Some(Ok(old)) = r {
                    if old != value {
                        a.filled.set(true);
                        a.set_dirty(true);
                        a.field_changed(page);
                    }
                } else if let Some(Err(e)) = r {
                    a.toast(&e);
                }
            }
        };
        let font_px = ((f.rect.h * 0.62).min(13.0) * s).max(6.0);
        match &f.kind {
            FieldKind::Text {
                multiline,
                password,
            } => {
                if *multiline {
                    let tv = gtk::TextView::builder()
                        .wrap_mode(gtk::WrapMode::WordChar)
                        .css_classes(["pr-field"])
                        .build();
                    if night {
                        tv.add_css_class("night");
                    }
                    tv.buffer().set_text(&f.value);
                    set_font_px(tv.upcast_ref(), font_px);
                    tv.buffer().connect_changed(move |b| {
                        commit(b.text(&b.start_iter(), &b.end_iter(), false).to_string())
                    });
                    let sw = gtk::ScrolledWindow::builder()
                        .child(&tv)
                        .hscrollbar_policy(gtk::PolicyType::Never)
                        .build();
                    Some(sw.upcast())
                } else {
                    let e = gtk::Entry::builder()
                        .text(&f.value)
                        .has_frame(false)
                        .visibility(!password)
                        .css_classes(["pr-field"])
                        .build();
                    if night {
                        e.add_css_class("night");
                    }
                    set_font_px(e.upcast_ref(), font_px);
                    if let Some(n) = f.max_len {
                        e.set_max_length(n as i32);
                    }
                    e.connect_changed(move |e| commit(e.text().to_string()));
                    Some(e.upcast())
                }
            }
            FieldKind::Check | FieldKind::Radio => {
                let c = gtk::CheckButton::builder()
                    .active(f.value == "true")
                    .halign(gtk::Align::Center)
                    .valign(gtk::Align::Center)
                    .css_classes(["pr-field-check"])
                    .build();
                if night {
                    c.add_css_class("night");
                }
                let me = self.me.borrow().clone();
                let radio = f.kind == FieldKind::Radio;
                if radio {
                    c.add_css_class("radio");
                }
                c.connect_toggled(move |c| {
                    // Clicking the chosen radio button again doesn't clear it.
                    if !radio || c.is_active() {
                        commit(c.is_active().to_string());
                    }
                    if radio {
                        // Radio siblings change too; redraw their widgets.
                        if let Some(a) = me.upgrade() {
                            glib::idle_add_local_once(move || a.refresh_fields());
                        }
                    }
                });
                Some(c.upcast())
            }
            // A list you may also type into: a text box with the choices on a button.
            FieldKind::Choice { editable: true, .. } => {
                let e = gtk::Entry::builder()
                    .text(&f.value)
                    .has_frame(false)
                    .css_classes(["pr-field"])
                    .secondary_icon_name("pan-down-symbolic")
                    .build();
                if night {
                    e.add_css_class("night");
                }
                set_font_px(e.upcast_ref(), font_px);
                e.connect_changed(move |e| commit(e.text().to_string()));
                let names = f.items.clone();
                e.connect_icon_press(move |e, _| {
                    let pop = gtk::Popover::new();
                    pop.set_parent(e);
                    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
                    for n in &names {
                        let row = gtk::Button::builder()
                            .label(n)
                            .css_classes(["flat"])
                            .build();
                        let (e2, p2, n2) = (e.clone(), pop.clone(), n.clone());
                        row.connect_clicked(move |_| {
                            e2.set_text(&n2);
                            p2.popdown();
                        });
                        b.append(&row);
                    }
                    let sw = gtk::ScrolledWindow::builder()
                        .child(&b)
                        .propagate_natural_height(true)
                        .max_content_height(260)
                        .hscrollbar_policy(gtk::PolicyType::Never)
                        .build();
                    pop.set_child(Some(&sw));
                    drop_when_closed(&pop);
                    pop.popup();
                });
                Some(e.upcast())
            }
            FieldKind::Choice { .. } => {
                let items: Vec<&str> = f.items.iter().map(String::as_str).collect();
                let dd = gtk::DropDown::from_strings(&items);
                dd.add_css_class("pr-field-choice");
                if night {
                    dd.add_css_class("night");
                }
                // Nothing chosen must look like nothing chosen, not like the
                // first item (which wouldn't be in the saved file).
                dd.set_selected(
                    f.items
                        .iter()
                        .position(|x| *x == f.value)
                        .map_or(gtk::INVALID_LIST_POSITION, |i| i as u32),
                );
                let names = f.items.clone();
                dd.connect_selected_notify(move |d| {
                    if let Some(v) = names.get(d.selected() as usize) {
                        commit(v.clone());
                    }
                });
                Some(dd.upcast())
            }
            FieldKind::Signature => {
                let taken = self
                    .pdf
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| p.has_stamp_in(page, f.rect));
                let b = gtk::Button::builder()
                    .label(if taken { "" } else { "Sign here" })
                    .tooltip_text("Place your drawn signature here")
                    .css_classes(["flat", "pr-sign-here"])
                    .build();
                let me = self.me.borrow().clone();
                let rect = f.rect;
                b.connect_clicked(move |_| {
                    let Some(a) = me.upgrade() else { return };
                    if taken {
                        a.toast("Already signed. Ctrl+Z removes the signature.");
                    } else if a.signature.borrow().is_some() {
                        a.sign(page, rect);
                    } else {
                        crate::dialogs::draw_signature(&a);
                    }
                });
                Some(b.upcast())
            }
            _ => None,
        }
    }

    // ---------- tools ----------

    fn clear_selection(&self) {
        if self.selection.borrow_mut().take().is_some() {
            self.redraw_all();
        }
    }

    fn finish_gesture(&self, slot: &Slot, x1: f64, y1: f64, x2: f64, y2: f64) {
        let page = slot.page.get();
        if page < 0 {
            return;
        }
        let s = self.scale.get();
        let r = PtRect::from_corners(x1 / s, y1 / s, x2 / s, y2 / s);
        let drag = Drag {
            from: (x1 / s, y1 / s),
            to: (x2 / s, y2 / s),
        };
        let click = r.w * s < 4.0 && r.h * s < 4.0;
        match self.tool.get() {
            Tool::Select => {
                if click {
                    self.clear_selection();
                    self.show_note_at(slot, x1 / s, y1 / s);
                    return;
                }
                let boxes = self
                    .pdf
                    .borrow()
                    .as_ref()
                    .map(|p| p.selection_boxes(page, drag))
                    .unwrap_or_default();
                if boxes.is_empty() {
                    self.clear_selection();
                    return;
                }
                *self.selection.borrow_mut() = Some((page, boxes, drag));
                self.redraw_all();
                self.selection_popover(slot, x2, y2);
            }
            Tool::Highlight => {
                if click {
                    return;
                }
                let boxes = self
                    .pdf
                    .borrow()
                    .as_ref()
                    .map(|p| p.selection_boxes(page, drag))
                    .unwrap_or_default();
                self.highlight(page, &boxes);
            }
            Tool::Note => {
                if click {
                    self.ask_note(page, x1 / s, y1 / s);
                }
            }
            Tool::Sign => {
                let shape = self
                    .signature
                    .borrow()
                    .as_ref()
                    .map(|i| i.height() as f64 / i.width().max(1) as f64);
                let Some(aspect) = shape else {
                    crate::dialogs::draw_signature(&self.rc());
                    return;
                };
                let rect = if click {
                    let (x, y) = (x1 / s, y1 / s);
                    let field = self.pdf.borrow().as_ref().and_then(|p| {
                        p.page_fields(page)
                            .into_iter()
                            .filter(|f| f.kind == FieldKind::Signature)
                            .map(|f| f.rect)
                            .find(|f| f.contains(x, y))
                    });
                    field.unwrap_or(PtRect {
                        x: x - 75.0,
                        y: y - 75.0 * aspect,
                        w: 150.0,
                        h: 150.0 * aspect,
                    })
                } else {
                    r
                };
                self.sign(page, rect);
            }
        }
    }

    /// Place the drawn signature inside `area`, keeping its shape and keeping
    /// it on the page.
    fn sign(&self, page: i32, area: PtRect) {
        let Some(img) = self.signature.borrow().clone() else {
            return;
        };
        let res = self.pdf.borrow().as_ref().map(|p| {
            let rect = area.fit(img.width() as f64, img.height() as f64, p.size(page));
            p.add_signature_stamp(page, rect, &img)
        });
        match res {
            Some(Ok(annot)) => {
                self.push_annot(page, annot, "signature");
                self.refresh_fields();
                self.set_tool(Tool::Select);
                self.toast("Drawn signature placed. Ctrl+Z removes it.");
            }
            Some(Err(e)) => self.toast(&e),
            None => {}
        }
    }

    fn push_annot(&self, page: i32, annot: poppler::Annot, what: &'static str) {
        self.undo
            .borrow_mut()
            .push(Undo::Annot { page, annot, what });
        self.set_dirty(true);
        self.invalidate();
        self.refresh_thumb(page);
        // So Ctrl+Z undoes this mark, not typing in a box used earlier.
        gtk::prelude::GtkWindowExt::set_focus(&self.win, gtk::Widget::NONE);
    }

    /// A field changed: redraw its page and thumbnail once typing pauses.
    fn field_changed(&self, page: i32) {
        self.generation.set(self.generation.get() + 1);
        let me = self.field_gen.get() + 1;
        self.field_gen.set(me);
        let w = self.me.borrow().clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
            if let Some(a) = w.upgrade()
                && a.field_gen.get() == me
            {
                a.redraw_all();
                a.refresh_thumb(page);
            }
        });
    }

    /// Re-render one sidebar thumbnail (after a mark lands on that page).
    pub fn refresh_thumb(&self, page: i32) {
        if page >= 0 && (page as u32) < self.thumbs_model.n_items() {
            let s = page.to_string();
            self.thumbs_model.splice(page as u32, 1, &[s.as_str()]);
            self.update_subtitle();
        }
    }

    fn highlight(&self, page: i32, boxes: &[PtRect]) {
        let a = self
            .pdf
            .borrow()
            .as_ref()
            .and_then(|p| p.add_highlight(page, boxes));
        if let Some(annot) = a {
            self.push_annot(page, annot, "highlight");
        }
    }

    fn selection_popover(&self, slot: &Slot, x: f64, y: f64) {
        let pop = gtk::Popover::builder()
            .has_arrow(true)
            .autohide(true)
            .build();
        pop.set_parent(&slot.overlay);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let copy = gtk::Button::with_label("Copy");
        let hl = gtk::Button::with_label("Highlight");
        b.append(&copy);
        b.append(&hl);
        let bus_live = self
            .bus
            .borrow()
            .as_ref()
            .map(|b| b.has_clients())
            .unwrap_or(false);
        let ask = gtk::Button::builder()
            .label("Ask Phosphor")
            .tooltip_text(if bus_live {
                "Send this text and its page number to Phosphor to explain"
            } else {
                "Turn on Phosphor Link (main menu) and start Phosphor to ask about text"
            })
            .sensitive(bus_live)
            .build();
        b.append(&ask);
        pop.set_child(Some(&b));
        let w = self.me.borrow().clone();
        let p2 = pop.clone();
        copy.connect_clicked(move |_| {
            if let Some(a) = w.upgrade() {
                a.copy_selection();
            }
            p2.popdown();
        });
        let w = self.me.borrow().clone();
        let p2 = pop.clone();
        hl.connect_clicked(move |_| {
            if let Some(a) = w.upgrade() {
                let sel = a.selection.borrow_mut().take();
                if let Some((page, boxes, _)) = sel {
                    a.highlight(page, &boxes);
                }
            }
            p2.popdown();
        });
        let w = self.me.borrow().clone();
        let p2 = pop.clone();
        ask.connect_clicked(move |_| {
            if let Some(a) = w.upgrade() {
                let page = a.selection.borrow().as_ref().map(|s| s.0);
                if let (Some(t), Some(page)) = (a.selected_text(), page)
                    && let Some(bus) = a.bus.borrow().as_ref()
                {
                    bus.broadcast(&serde_json::json!({
                        "event": "explain_request",
                        "page": page + 1,
                        "text": t,
                        "document": a.pdf.borrow().as_ref().map(|p| p.title()),
                    }));
                    a.toast(&format!("Sent to Phosphor (page {})", page + 1));
                }
            }
            p2.popdown();
        });
        drop_when_closed(&pop);
        pop.popup();
    }

    fn selected_text(&self) -> Option<String> {
        let sel = self.selection.borrow();
        let (page, _, d) = sel.as_ref()?;
        let t = self.pdf.borrow().as_ref()?.text_between(*page, *d);
        (!t.trim().is_empty()).then_some(t)
    }

    fn ask_note(&self, page: i32, x: f64, y: f64) {
        let d = adw::AlertDialog::new(Some("Add Note"), None);
        let tv = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .height_request(110)
            .width_request(320)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        let sw = gtk::ScrolledWindow::builder()
            .child(&tv)
            .css_classes(["card"])
            .build();
        d.set_extra_child(Some(&sw));
        d.add_response("cancel", "Cancel");
        d.add_response("add", "Add Note");
        d.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("add"));
        let a = self.rc();
        let tv2 = tv.clone();
        d.connect_response(None, move |_, r| {
            let tv = &tv2;
            if r != "add" {
                return;
            }
            let b = tv.buffer();
            let text = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
            if text.trim().is_empty() {
                return;
            }
            let annot = a
                .pdf
                .borrow()
                .as_ref()
                .and_then(|p| p.add_note(page, x - 10.0, y - 10.0, &text));
            if let Some(annot) = annot {
                a.push_annot(page, annot, "note");
            }
        });
        d.present(Some(&self.win));
        tv.grab_focus();
    }

    fn show_note_at(&self, slot: &Slot, x: f64, y: f64) {
        let page = slot.page.get();
        let notes = self
            .pdf
            .borrow()
            .as_ref()
            .map(|p| p.notes(page))
            .unwrap_or_default();
        let Some((r, text)) = notes.into_iter().find(|(r, _)| {
            x >= r.x - 4.0 && x <= r.x + r.w + 4.0 && y >= r.y - 4.0 && y <= r.y + r.h + 4.0
        }) else {
            return;
        };
        let s = self.scale.get();
        let pop = gtk::Popover::new();
        pop.set_parent(&slot.overlay);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(
            (r.x * s) as i32,
            (r.y * s) as i32,
            (r.w * s) as i32,
            (r.h * s) as i32,
        )));
        let l = gtk::Label::builder()
            .label(if text.is_empty() {
                "(empty note)"
            } else {
                &text
            })
            .wrap(true)
            .max_width_chars(40)
            .selectable(true)
            .margin_start(6)
            .margin_end(6)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        pop.set_child(Some(&l));
        drop_when_closed(&pop);
        pop.popup();
    }

    pub fn undo_last(&self) {
        let Some(u) = self.undo.borrow_mut().pop() else {
            self.toast("Nothing to undo");
            return;
        };
        match u {
            Undo::Annot { page, annot, what } => {
                if let Some(p) = self.pdf.borrow().as_ref() {
                    p.remove_annot(page, &annot);
                }
                self.toast(&format!("Removed {what}"));
                self.refresh_fields();
                let a = self.rc();
                glib::idle_add_local_once(move || a.refresh_thumb(page));
            }
            Undo::Fill { old } => {
                if let Some(p) = self.pdf.borrow().as_ref() {
                    for (id, v) in &old {
                        let _ = p.set_field(*id, v);
                    }
                }
                self.toast(&format!("Undid autofill of {} field(s)", old.len()));
                self.refresh_fields();
            }
        }
        self.set_dirty(true);
        self.invalidate();
    }

    // ---------- search ----------

    fn start_search(&self, needle: String) {
        let gen_now = self.search_gen.get() + 1;
        self.search_gen.set(gen_now);
        self.hits.borrow_mut().clear();
        self.cur_hit.set(None);
        self.redraw_all();
        if needle.trim().is_empty() {
            self.search_label.set_label("");
            return;
        }
        let n = self.pdf.borrow().as_ref().map(|p| p.n_pages()).unwrap_or(0);
        self.search_label.set_label("Searching…");
        let w = self.me.borrow().clone();
        let next = Cell::new(0);
        let start_page = self.current_page();
        glib::idle_add_local(move || {
            let Some(a) = w.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if a.search_gen.get() != gen_now {
                return glib::ControlFlow::Break;
            }
            let from = next.get();
            let mut to = from;
            let started = std::time::Instant::now();
            {
                let pdf = a.pdf.borrow();
                let Some(p) = pdf.as_ref() else {
                    return glib::ControlFlow::Break;
                };
                let mut hits = a.hits.borrow_mut();
                // A slice of about one frame at a time, however heavy the pages.
                while to < n && started.elapsed().as_millis() < 12 {
                    for r in p.find(to, &needle) {
                        hits.push((to, r));
                    }
                    to += 1;
                }
            }
            next.set(to);
            let found = a.hits.borrow().len();
            if a.cur_hit.get().is_none() && found > 0 {
                let first = a
                    .hits
                    .borrow()
                    .iter()
                    .position(|(p, _)| *p >= start_page)
                    .unwrap_or(0);
                if to >= n || a.hits.borrow().iter().any(|(p, _)| *p >= start_page) {
                    a.cur_hit.set(Some(first));
                    a.show_hit(first);
                }
            }
            a.redraw_all();
            if to >= n {
                a.update_search_label();
                glib::ControlFlow::Break
            } else {
                a.search_label.set_label(&format!("{found} so far…"));
                glib::ControlFlow::Continue
            }
        });
    }

    fn update_search_label(&self) {
        let n = self.hits.borrow().len();
        let l = match (n, self.cur_hit.get()) {
            (0, _) => "No matches".to_string(),
            (n, Some(i)) => format!("{} of {n}", i + 1),
            (n, None) => format!("{n} matches"),
        };
        self.search_label.set_label(&l);
    }

    fn step_hit(&self, d: i32) {
        let n = self.hits.borrow().len() as i32;
        if n == 0 {
            return;
        }
        let i = match self.cur_hit.get() {
            Some(i) => (i as i32 + d).rem_euclid(n),
            None => 0,
        } as usize;
        self.cur_hit.set(Some(i));
        self.show_hit(i);
        self.update_search_label();
        self.redraw_all();
    }

    /// Scroll so the match itself is in view, not just its page.
    fn show_hit(&self, i: usize) {
        let Some((page, r)) = self.hits.borrow().get(i).copied() else {
            return;
        };
        self.reveal(page, r.y + r.h / 2.0, 0.4);
        let adj = self.scroller.hadjustment();
        let s = self.scale.get();
        if adj.upper() > adj.page_size() + 1.0 {
            adj.set_value((r.x + r.w / 2.0) * s - adj.page_size() / 2.0);
        }
    }
}

fn children(f: &gtk::Fixed) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut c = f.first_child();
    while let Some(w) = c {
        c = w.next_sibling();
        out.push(w);
    }
    out
}

fn drop_when_closed(pop: &gtk::Popover) {
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || {
            if p.parent().is_some() {
                p.unparent();
            }
        });
    });
}

/// A style class for a font size, made on first use. (A text tag would only
/// reach text already in the box, not what's typed next.)
fn size_class(px: f64) -> String {
    thread_local! {
        static MADE: RefCell<std::collections::HashSet<i32>> = RefCell::default();
    }
    let half = (px * 2.0).round().max(8.0) as i32;
    let name = format!("pr-size-{half}");
    if MADE.with(|m| m.borrow_mut().insert(half))
        && let Some(d) = gdk::Display::default()
    {
        let css = gtk::CssProvider::new();
        css.load_from_string(&format!(
            "textview.{name} {{ font-size: {}px; }}",
            half as f64 / 2.0
        ));
        gtk::style_context_add_provider_for_display(
            &d,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2,
        );
    }
    name
}

fn set_font_px(w: &gtk::Widget, px: f64) {
    let attrs = gtk::pango::AttrList::new();
    attrs.insert(gtk::pango::AttrSize::new_size_absolute(
        (px * gtk::pango::SCALE as f64) as i32,
    ));
    if let Some(e) = w.downcast_ref::<gtk::Entry>() {
        e.set_attributes(&attrs);
    } else if let Some(tv) = w.downcast_ref::<gtk::TextView>() {
        tv.add_css_class(&size_class(px));
    }
}

fn surface_to_texture(s: &mut cairo::ImageSurface) -> Option<gdk::Texture> {
    s.flush();
    let w = s.width();
    let h = s.height();
    let stride = s.stride() as usize;
    let data = s.data().ok()?.to_vec();
    let bytes = glib::Bytes::from_owned(data);
    Some(
        gdk::MemoryTexture::new(
            w,
            h,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &bytes,
            stride,
        )
        .upcast(),
    )
}

/// Handle a request from the Phosphor bus (on the main thread).
pub fn handle_bus(a: &Rc<App>, req: bus::Request) {
    use serde_json::json;
    let reply = req.reply.clone();
    let send = move |v: serde_json::Value| {
        let _ = reply.send(v);
    };
    let need_doc = || -> Result<(), serde_json::Value> {
        if a.pdf.borrow().is_none() {
            Err(bus::err("No PDF is open in Phosphor Read."))
        } else {
            Ok(())
        }
    };
    match req.tool.as_str() {
        "text" => {
            if let Err(e) = need_doc() {
                return send(e);
            }
            let page = req.args.get("page").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
            let pdf = a.pdf.borrow();
            let p = pdf.as_ref().unwrap();
            if page < 1 || page > p.n_pages() {
                return send(bus::err(format!(
                    "Page {page} doesn't exist (1–{}).",
                    p.n_pages()
                )));
            }
            send(bus::ok(
                json!({"page": page, "text": p.page_text(page - 1), "document": p.title()}),
            ));
        }
        "summarise_request" => {
            if let Err(e) = need_doc() {
                return send(e);
            }
            let max = req
                .args
                .get("max_chars")
                .and_then(|v| v.as_u64())
                .unwrap_or(60_000) as usize;
            let pdf = a.pdf.borrow();
            let p = pdf.as_ref().unwrap();
            let mut chunks = Vec::new();
            let mut total = 0;
            let mut truncated = false;
            for i in 0..p.n_pages() {
                let t = p.page_text(i);
                if total + t.len() > max {
                    truncated = true;
                    break;
                }
                total += t.len();
                chunks.push(json!({"page": i + 1, "text": t}));
            }
            send(bus::ok(json!({
                "document": p.title(),
                "pages": p.n_pages(),
                "chunks": chunks,
                "truncated": truncated,
                "instructions": "Summarise from these chunks only. Cite the page number for every point."
            })));
        }
        "fields" => {
            if let Err(e) = need_doc() {
                return send(e);
            }
            let fields = a.pdf.borrow().as_ref().unwrap().fields();
            let list: Vec<_> = fields
                .iter()
                .map(|f| {
                    json!({
                        "field_id": f.id,
                        "page": f.page + 1,
                        "name": f.name,
                        "label": f.label,
                        "type": match &f.kind {
                            FieldKind::Text { multiline: true, .. } => "text_multiline",
                            FieldKind::Text { .. } => "text",
                            FieldKind::Check => "checkbox",
                            FieldKind::Radio => "radio",
                            FieldKind::Button => "button",
                            FieldKind::Choice { .. } => "choice",
                            FieldKind::Signature => "signature",
                            FieldKind::Unknown => "unknown",
                        },
                        "filled": !f.value.is_empty() && f.value != "false",
                        "read_only": f.read_only,
                        "choices": f.items,
                    })
                })
                .collect();
            crate::dialogs::with_keyring(a, move |a| {
                let keys = crate::dialogs::active_profile_keys(a);
                send(bus::ok(json!({"fields": list, "profile_keys": keys,
                "note": "Field values aren't shared. propose_fill maps fields to profile keys; Read fills the values after the user approves."})));
            });
        }
        "propose_fill" => {
            if let Err(e) = need_doc() {
                return send(e);
            }
            let fills: Vec<(i32, String)> = req
                .args
                .get("fills")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|f| {
                            Some((
                                f.get("field_id")?.as_i64()? as i32,
                                f.get("profile_key")?.as_str()?.to_owned(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let reason = req
                .args
                .get("reason")
                .and_then(|v| v.as_str())
                .map(str::to_owned);
            if a.proposal_open.replace(true) {
                return send(bus::err(
                    "Another suggestion is still waiting for the user.",
                ));
            }
            let a2 = a.clone();
            let done = move |v| {
                a2.proposal_open.set(false);
                send(v);
            };
            crate::dialogs::with_keyring(a, move |a| {
                crate::dialogs::preview_fill(a, fills, reason, true, Box::new(done))
            });
        }
        "open" => {
            let path = req.args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            match crate::dialogs::vet_open_path(path) {
                Ok(p) => {
                    if a.proposal_open.replace(true) {
                        return send(bus::err(
                            "Another suggestion is still waiting for the user.",
                        ));
                    }
                    let a2 = a.clone();
                    let done = move |v| {
                        a2.proposal_open.set(false);
                        send(v);
                    };
                    crate::dialogs::confirm_bus_open(a, p, Box::new(done))
                }
                Err(e) => send(bus::err(e)),
            }
        }
        "show_answer" => {
            let text = req
                .args
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let page = req
                .args
                .get("page")
                .and_then(|v| v.as_i64())
                .map(|p| p as i32);
            if text.trim().is_empty() {
                return send(bus::err("Empty answer"));
            }
            crate::dialogs::show_answer(a, &text, page);
            send(bus::ok(json!({"shown": true})));
        }
        other => send(bus::err(format!(
            "Unknown tool \"{other}\". See --tool-schema."
        ))),
    }
}
