// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Looks (tokens copied from Phosphor Mic's src/theme.rs, unchanged). "Phosphor Modern" (the default) is the MODERN look from Phosphor,
//! carried over token for token so the Cate-Tech apps match: flat, dark,
//! calm colors, Inter-first sans text, no screen effects.
//! "System" follows the desktop's own light/dark libadwaita colors.

use gtk::gdk;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    PhosphorModern,
    System,
}

impl Look {
    pub fn id(self) -> &'static str {
        match self {
            Look::PhosphorModern => "modern",
            Look::System => "system",
        }
    }

    #[allow(dead_code)]
    pub fn from_id(id: &str) -> Look {
        match id {
            "system" => Look::System,
            _ => Look::PhosphorModern,
        }
    }
}

/// Phosphor MODERN tokens (phosphor/ui/theme.py, `_MODERN`).
mod modern {
    pub const DEFAULT_BG: &str = "#111318"; // window
    pub const DEFAULT_FG: &str = "#e3e6ec";
    pub const PANEL_BG: &str = "#0d0f13"; // header bar
    pub const PANEL_FACE: &str = "#171a21"; // cards / rows
    pub const PANEL_EDGE: &str = "#262b35";
    pub const LABEL: &str = "#c4c9d4";
    pub const DIM: &str = "#737b8a";
    pub const ACCENT: &str = "#8ab4ff";
    pub const SELECT_BG: &str = "#24314a";
    pub const BTN: &str = "#1b1f27";
    pub const INPUT_BG: &str = "#14171d";
    pub const STATUS_BG: &str = "#0b0d10";
    pub const GREEN: &str = "#4ade80";
    pub const AMBER: &str = "#f2b25c";
    pub const RED: &str = "#f26b6b";
    pub const FONT: &str = r#""Inter", "Noto Sans", "Cantarell", "DejaVu Sans", sans-serif"#;
}

/// Widget styling shared by every look (meters, readouts).
fn base_css(look: Look) -> String {
    let (ok, hot) = match look {
        Look::PhosphorModern => (modern::GREEN, modern::AMBER),
        Look::System => ("#2ec27e", "#e5a50a"),
    };
    format!(
        r#"
/* Phosphor Read */
listview.pr-pages, listview.pr-pages > row {{ background: transparent; }}
listview.pr-pages > row {{ padding: 10px 0; }}
listview.pr-pages > row:hover, listview.pr-pages > row:selected {{ background: transparent; }}
.pr-page {{ box-shadow: 0 0 0 1px rgba(255,255,255,0.14), 0 6px 18px rgba(0,0,0,0.45); }}
.pr-thumb {{ border: 1px solid rgba(255,255,255,0.14); }}
.pr-thumbs > row:selected .pr-thumb {{ border: 2px solid {ok}; }}
.pr-thumb-label {{ font-feature-settings: "tnum"; }}
.pr-field {{ min-height: 0; padding: 0 3px; border-radius: 2px; background-color: #e8f0ff;
             color: #000; caret-color: #000; box-shadow: inset 0 -2px {ok}; }}
.pr-field.night {{ background-color: #171a21; color: #e3e6ec; caret-color: #e3e6ec; }}
.pr-field-check {{ min-height: 0; min-width: 0; padding: 0; }}
.pr-field-check check {{ background-color: #ffffff; color: #111318; border: 1.5px solid #3a4150;
                         box-shadow: inset 0 -2px {ok}; min-width: 12px; min-height: 12px; }}
.pr-field-check check:checked {{ background-color: #ffffff; color: #111318; }}
.pr-field-check.night check, .pr-field-check.night check:checked {{ background-color: #171a21; color: #e3e6ec; border-color: #c4c9d4; }}
dropdown.pr-field-choice > button {{ min-height: 0; padding: 0 4px; border-radius: 2px;
    background-color: #e8f0ff; color: #000; box-shadow: inset 0 -2px {ok}; }}
dropdown.pr-field-choice.night > button {{ background-color: #171a21; color: #e3e6ec; }}
.pr-zoom {{ font-feature-settings: "tnum"; min-width: 52px; }}
.pr-ai-label {{ color: {hot}; font-weight: bold; }}
.pr-sigpad {{ background-color: #f4f5f7; border-radius: 8px; }}
.pr-result {{ color: {ok}; }}
.pr-field-check.radio check {{ border-radius: 99px; }}
button.pr-sign-here, button.pr-sign-here:hover, button.pr-sign-here:active {{ background-color: rgba(74,222,128,0.10); }}
button.pr-sign-here:hover {{ background-color: rgba(74,222,128,0.22); }}
.pr-sign-here {{ min-height: 0; padding: 0; border: 1px dashed {ok}; border-radius: 2px; color: #1b6b3a; }}
.pr-credit {{ font-size: 0.78em; padding: 2px 0 3px 0; opacity: 0.72; }}
"#
    )
}

/// Phosphor Modern as libadwaita colors. libadwaita 1.6+ reads CSS
/// variables; 1.5 reads `@define-color`. Each version gets only the syntax it
/// understands, so neither logs parse warnings.
fn modern_css() -> String {
    use modern::*;
    let pairs: [(&str, &str); 26] = [
        ("window_bg_color", DEFAULT_BG),
        ("window_fg_color", DEFAULT_FG),
        ("view_bg_color", DEFAULT_BG),
        ("view_fg_color", DEFAULT_FG),
        ("headerbar_bg_color", PANEL_BG),
        ("headerbar_fg_color", DEFAULT_FG),
        ("headerbar_border_color", PANEL_EDGE),
        ("headerbar_backdrop_color", PANEL_BG),
        ("headerbar_shade_color", "rgba(0,0,0,0.6)"),
        ("card_bg_color", PANEL_FACE),
        ("card_fg_color", DEFAULT_FG),
        ("card_shade_color", "rgba(0,0,0,0.5)"),
        ("popover_bg_color", PANEL_FACE),
        ("popover_fg_color", DEFAULT_FG),
        ("dialog_bg_color", PANEL_FACE),
        ("dialog_fg_color", DEFAULT_FG),
        ("accent_bg_color", SELECT_BG),
        ("accent_fg_color", "#ffffff"),
        ("accent_color", ACCENT),
        ("success_color", GREEN),
        ("success_bg_color", "#1f6b3d"),
        ("warning_color", AMBER),
        ("warning_bg_color", "#7a5520"),
        ("error_color", RED),
        ("destructive_bg_color", "#a63a3a"),
        ("borders", PANEL_EDGE),
    ];
    let new_syntax = adw::major_version() > 1 || adw::minor_version() >= 6;
    let mut css = String::new();
    if new_syntax {
        css.push_str(":root {\n");
        for (k, v) in pairs {
            css.push_str(&format!("  --{}: {v};\n", k.replace('_', "-")));
        }
        css.push_str("}\n");
    } else {
        for (k, v) in pairs {
            css.push_str(&format!("@define-color {k} {v};\n"));
        }
    }
    css.push_str(&format!(
        r#"
window, .background {{ font-family: {FONT}; }}
.dim-label, row .subtitle, preferencesgroup .description {{ color: {DIM}; opacity: 1; }}
row .title {{ color: {LABEL}; }}
headerbar {{ box-shadow: inset 0 -1px {PANEL_EDGE}; }}
.boxed-list, list.boxed-list {{ box-shadow: 0 0 0 1px {PANEL_EDGE}; }}
banner > revealer > widget {{ background-color: {STATUS_BG}; }}
button.flat:hover, menubutton > button:hover {{ background-color: {BTN}; }}
dropdown > button, entry {{ background-color: {INPUT_BG}; }}
scale trough {{ background-color: {PANEL_EDGE}; }}
scale highlight {{ background-color: {ACCENT}; }}
levelbar trough {{ background-color: {STATUS_BG}; }}
"#
    ));
    css
}

/// Keeps the providers so looks can be switched live.
pub struct Themer {
    base: gtk::CssProvider,
    look: gtk::CssProvider,
}

impl Themer {
    pub fn install() -> Themer {
        let t = Themer {
            base: gtk::CssProvider::new(),
            look: gtk::CssProvider::new(),
        };
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &t.look,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            gtk::style_context_add_provider_for_display(
                &display,
                &t.base,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
        t
    }

    pub fn apply(&self, look: Look) {
        let sm = adw::StyleManager::default();
        match look {
            Look::PhosphorModern => {
                // Modern is a dark look regardless of the desktop setting.
                sm.set_color_scheme(adw::ColorScheme::ForceDark);
                self.look.load_from_string(&modern_css());
            }
            Look::System => {
                sm.set_color_scheme(adw::ColorScheme::Default);
                self.look.load_from_string("");
            }
        }
        self.base.load_from_string(&base_css(look));
    }
}
