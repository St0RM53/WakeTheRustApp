//! All screens. Pointer-only custom switch / alarm buttons are deliberate:
//! egui's built-in Checkbox/Button activate on Space/Enter when focused,
//! which is exactly the sleepy-mistake hazard this app is designed to avoid
//! (see the "safe keyboard" spec). Generic click-sense widgets do not
//! respond to the keyboard.

use crate::model::{
    format_datetime, format_time_of_day, format_until, new_id, parse_time_input, series_times, Alarm, DateFormat,
    Group, Profile, Schedule, SoundSource, SortMode, TimeFormat, WEEKDAYS,
};
use crate::{display_label, now, s, App, CountdownMode, MissedItem, ScrollKind, Tab};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use egui::{ComboBox, RichText, ScrollArea, Sense, Slider, TextEdit, Ui};
use std::collections::HashMap;
use std::path::PathBuf;

// ---------------- design system: palettes, icons, type scale ----------------

pub const T_DISPLAY: f32 = 34.0;
pub const T_TITLE: f32 = 20.0;
pub const T_SECTION: f32 = 13.0;
pub const T_BODY: f32 = 16.0;
pub const T_BUTTON: f32 = 15.0;
pub const T_SMALL: f32 = 13.0;
/// The one spacing unit for the alarm list: outer margins, card padding,
/// gaps between cards and gaps between elements inside a card.
pub const LIST_MARGIN: f32 = 16.0;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: egui::Color32,
    pub panel: egui::Color32,
    pub card: egui::Color32,
    pub input: egui::Color32,
    pub border: egui::Color32,
    pub text: egui::Color32,
    pub muted: egui::Color32,
    pub accent: egui::Color32,
    pub accent_text: egui::Color32,
    pub titlebar: egui::Color32,
    pub titlebar_text: egui::Color32,
    pub success: egui::Color32,
    pub warning: egui::Color32,
    pub danger: egui::Color32,
    pub violet: egui::Color32,
    pub magenta: egui::Color32,
}

impl Palette {
    fn sidebar_dark() -> Self {
        let c = |r: u8, g: u8, b: u8| egui::Color32::from_rgb(r, g, b);
        Self {
                dark: true,
                bg: c(20, 22, 26),
                panel: c(27, 30, 37),
                card: c(34, 38, 47),
                input: c(24, 26, 32),
                border: c(48, 55, 68),
                text: c(232, 236, 243),
                muted: c(152, 162, 179),
                accent: c(90, 162, 255),
                accent_text: c(10, 18, 32),
                titlebar: c(48, 55, 68), // matches collapse strip (pal.border)
                titlebar_text: c(204, 204, 204),
                success: c(63, 185, 111),
                warning: c(240, 160, 60),
                danger: c(240, 100, 90),
                violet: c(167, 139, 250),
                magenta: c(232, 121, 198),
            }
    }

    fn sidebar_light() -> Self {
        let c = |r: u8, g: u8, b: u8| egui::Color32::from_rgb(r, g, b);
        Self {
                dark: false,
                bg: c(238, 241, 245),
                panel: c(255, 255, 255),
                card: c(255, 255, 255),
                input: c(247, 249, 252),
                border: c(215, 221, 231),
                text: c(22, 32, 46),
                muted: c(101, 115, 138),
                accent: c(37, 99, 235),
                accent_text: c(255, 255, 255),
                titlebar: c(215, 221, 231), // matches collapse strip (pal.border)
                titlebar_text: c(66, 66, 66),
                success: c(31, 157, 99),
                warning: c(217, 119, 6),
                danger: c(220, 58, 53),
                violet: c(124, 58, 237),
                magenta: c(192, 38, 211),
            }
    }
    /// The one design (sidebar), in dark or light palette per the header toggle.
    pub fn for_dark_mode(dark_mode: bool) -> Self {
        if dark_mode {
            Self::sidebar_dark()
        } else {
            Self::sidebar_light()
        }
    }

    /// Selection highlight that keeps normal text readable on top of it
    /// (egui paints selected dropdown items with this fill under regular
    /// text colour): a darkened accent on dark palettes, a light tint
    /// of the accent on light palettes.
    pub fn selection_bg(&self) -> egui::Color32 {
        if self.dark {
            self.accent.gamma_multiply(0.3)
        } else {
            let c = self.accent;
            let mix = |v: u8| (v as u16 * 25 / 100 + 255u16 * 75 / 100) as u8;
            egui::Color32::from_rgb(mix(c.r()), mix(c.g()), mix(c.b()))
        }
    }

    pub fn accent_soft(&self) -> egui::Color32 {
        self.selection_bg()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Clock,
    Sliders,
    Hourglass,
    Stopwatch,
    Gear,
    Plus,
    Pencil,
    Copy,
    Skip,
    Trash,
    Play,
    Pause,
    Stop,
    Reset,
    Save,
    Search,
    Flag,
    Folder,
    XIcon,
    Power,
    Check,
    Warn,
    Sun,
    Moon,
    ChevronLeft,
    ChevronRight,
    WinMin,
    WinMax,
    WinRestore,
    Info,
}

/// Paint a real vector icon with egui painter shapes (no emoji/font glyphs).
pub fn paint_icon(painter: &egui::Painter, center: egui::Pos2, size: f32, kind: IconKind, col: egui::Color32, bg: egui::Color32) {
    let u = size / 2.0;
    let p = |x: f32, y: f32| egui::pos2(center.x + x * u, center.y + y * u);
    let s = egui::Stroke::new((size * 0.09).max(1.3), col);
    let seg = |a: egui::Pos2, b: egui::Pos2, stroke: egui::Stroke| {
        painter.line_segment([a, b], stroke);
    };
    let poly = |pts: Vec<egui::Pos2>, fill: egui::Color32, stroke: egui::Stroke| {
        painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
    };
    match kind {
        IconKind::Clock => {
            painter.circle_stroke(p(0.0, 0.06), 0.62 * u, s);
            painter.circle_filled(p(-0.58, -0.58), 0.15 * u, col);
            painter.circle_filled(p(0.58, -0.58), 0.15 * u, col);
            seg(p(-0.42, 0.58), p(-0.66, 0.84), s);
            seg(p(0.42, 0.58), p(0.66, 0.84), s);
            seg(p(0.0, 0.06), p(0.0, -0.34), s);
            seg(p(0.0, 0.06), p(0.3, 0.24), s);
            painter.circle_filled(p(0.0, 0.06), 0.09 * u, col);
        }
        IconKind::Sliders => {
            for (y, kx) in [(-0.45f32, 0.28f32), (0.0, -0.3), (0.45, 0.12)] {
                seg(p(-0.75, y), p(kx - 0.21, y), s);
                seg(p(kx + 0.21, y), p(0.75, y), s);
                painter.circle_stroke(p(kx, y), 0.15 * u, egui::Stroke::new(0.12 * u, col));
            }
        }
        IconKind::Hourglass => {
            poly(
                vec![p(-0.5, -0.7), p(0.5, -0.7), p(0.16, 0.0), p(0.5, 0.7), p(-0.5, 0.7), p(-0.16, 0.0)],
                egui::Color32::TRANSPARENT,
                s,
            );
            // Sand as dots in the top chamber (tapering to the neck),
            // with the original vertical stream line; bottom empty.
            let dot = |x: f32, y: f32, r: f32| painter.circle_filled(p(x, y), r * u, col);
            for dx in [-0.17, 0.0, 0.17] {
                dot(dx, -0.50, 0.07);
            }
            for dx in [-0.10, 0.10] {
                dot(dx, -0.33, 0.07);
            }
            dot(0.0, -0.17, 0.065);
            seg(p(0.0, -0.05), p(0.0, 0.3), s);
        }
        IconKind::Stopwatch => {
            painter.rect_filled(egui::Rect::from_min_max(p(-0.22, -0.88), p(0.22, -0.62)), 2.0, col);
            seg(p(0.0, -0.62), p(0.0, -0.42), s);
            seg(p(0.48, -0.4), p(0.68, -0.6), egui::Stroke::new(size * 0.13, col));
            painter.circle_stroke(p(0.0, 0.18), 0.6 * u, s);
            seg(p(0.0, 0.18), p(0.0, -0.2), s);
            seg(p(0.0, 0.18), p(0.32, 0.38), s);
        }
        IconKind::Gear => {
            let thick = egui::Stroke::new(size * 0.18, col);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (dx, dy) = (a.cos(), a.sin());
                seg(p(dx * 0.5, dy * 0.5), p(dx * 0.88, dy * 0.88), thick);
            }
            painter.circle_stroke(p(0.0, 0.0), 0.56 * u, egui::Stroke::new(size * 0.14, col));
            painter.circle_filled(p(0.0, 0.0), 0.2 * u, col);
        }
        IconKind::Plus => {
            painter.rect_filled(egui::Rect::from_min_max(p(-0.62, -0.18), p(0.62, 0.18)), 2.0, col);
            painter.rect_filled(egui::Rect::from_min_max(p(-0.18, -0.62), p(0.18, 0.62)), 2.0, col);
        }
        IconKind::Pencil => {
            let rot = |x: f32, y: f32| {
                let (ca, sa) = (0.7071f32, -0.7071f32);
                p(x * ca - y * sa, x * sa + y * ca)
            };
            poly(vec![rot(-0.2, -0.7), rot(0.2, -0.7), rot(0.2, 0.25), rot(-0.2, 0.25)], col, egui::Stroke::NONE);
            poly(vec![rot(-0.2, 0.25), rot(0.2, 0.25), rot(0.0, 0.75)], col.gamma_multiply(0.55), egui::Stroke::NONE);
            seg(rot(-0.2, -0.42), rot(0.2, -0.42), egui::Stroke::new(size * 0.07, bg));
        }
        IconKind::Copy => {
            painter.rect_stroke(egui::Rect::from_min_max(p(0.02, -0.72), p(0.72, -0.02)), 3.0, s, egui::StrokeKind::Inside);
            painter.rect(egui::Rect::from_min_max(p(-0.72, -0.02), p(-0.02, 0.72)), 3.0, bg, s, egui::StrokeKind::Inside);
        }
        IconKind::Skip => {
            poly(vec![p(-0.6, -0.52), p(0.22, 0.0), p(-0.6, 0.52)], col, egui::Stroke::NONE);
            painter.rect_filled(egui::Rect::from_min_max(p(0.38, -0.52), p(0.66, 0.52)), 2.0, col);
        }
        IconKind::Trash => {
            painter.rect_filled(egui::Rect::from_min_max(p(-0.68, -0.6), p(0.68, -0.4)), 2.0, col);
            seg(p(-0.2, -0.6), p(-0.12, -0.82), s);
            seg(p(-0.12, -0.82), p(0.12, -0.82), s);
            seg(p(0.12, -0.82), p(0.2, -0.6), s);
            poly(vec![p(-0.48, -0.28), p(0.48, -0.28), p(0.3, 0.72), p(-0.3, 0.72)], egui::Color32::TRANSPARENT, s);
            for x in [-0.2f32, 0.0, 0.2] {
                seg(p(x, -0.05), p(x * 0.66, 0.5), egui::Stroke::new(size * 0.07, col));
            }
        }
        IconKind::Play => {
            poly(vec![p(-0.42, -0.52), p(0.55, 0.0), p(-0.42, 0.52)], col, egui::Stroke::NONE);
        }
        IconKind::Pause => {
            painter.rect_filled(egui::Rect::from_min_max(p(-0.5, -0.55), p(-0.14, 0.55)), 2.0, col);
            painter.rect_filled(egui::Rect::from_min_max(p(0.14, -0.55), p(0.5, 0.55)), 2.0, col);
        }
        IconKind::Stop => {
            painter.rect_filled(egui::Rect::from_min_max(p(-0.48, -0.48), p(0.48, 0.48)), 4.0, col);
        }
        IconKind::Reset => {
            let mut prev: Option<egui::Pos2> = None;
            for i in 0..=20 {
                let a = 0.7 + (i as f32 / 20.0) * 4.4;
                let pt = p(a.cos() * 0.6, a.sin() * 0.6);
                if let Some(pr) = prev {
                    seg(pr, pt, s);
                }
                prev = Some(pt);
            }
            let a0 = 0.7f32;
            let tip = p(a0.cos() * 0.6, a0.sin() * 0.6);
            poly(
                vec![tip, p(a0.cos() * 0.6 - 0.34, a0.sin() * 0.6 + 0.1), p(a0.cos() * 0.6 + 0.02, a0.sin() * 0.6 + 0.38)],
                col,
                egui::Stroke::NONE,
            );
        }
        IconKind::Save => {
            painter.rect(egui::Rect::from_min_max(p(-0.62, -0.68), p(0.62, 0.68)), 3.0, egui::Color32::TRANSPARENT, s, egui::StrokeKind::Inside);
            painter.rect_filled(egui::Rect::from_min_max(p(-0.38, -0.68), p(0.38, -0.28)), 1.0, bg);
            painter.rect_filled(egui::Rect::from_min_max(p(-0.38, 0.12), p(0.38, 0.68)), 1.0, col);
        }
        IconKind::Search => {
            painter.circle_stroke(p(-0.16, -0.16), 0.46 * u, s);
            seg(p(0.18, 0.18), p(0.62, 0.62), egui::Stroke::new(size * 0.15, col));
        }
        IconKind::Flag => {
            seg(p(-0.45, -0.7), p(-0.45, 0.7), s);
            poly(vec![p(-0.45, -0.7), p(0.58, -0.48), p(-0.45, -0.22)], col, egui::Stroke::NONE);
        }
        IconKind::Folder => {
            poly(
                vec![p(-0.68, -0.3), p(-0.28, -0.3), p(-0.08, -0.55), p(0.68, -0.55), p(0.68, 0.55), p(-0.68, 0.55)],
                col.gamma_multiply(0.35),
                egui::Stroke::new(size * 0.07, col),
            );
        }
        IconKind::XIcon => {
            seg(p(-0.45, -0.45), p(0.45, 0.45), egui::Stroke::new(size * 0.13, col));
            seg(p(0.45, -0.45), p(-0.45, 0.45), egui::Stroke::new(size * 0.13, col));
        }
        IconKind::Power => {
            let mut prev: Option<egui::Pos2> = None;
            for i in 0..=24 {
                let a = -std::f32::consts::FRAC_PI_2 + 0.65 + (i as f32 / 24.0) * (std::f32::consts::TAU - 1.3);
                let pt = p(a.cos() * 0.58, a.sin() * 0.58 + 0.06);
                if let Some(pr) = prev {
                    seg(pr, pt, s);
                }
                prev = Some(pt);
            }
            seg(p(0.0, -0.7), p(0.0, 0.02), egui::Stroke::new(size * 0.13, col));
        }
        IconKind::Check => {
            seg(p(-0.52, 0.02), p(-0.16, 0.4), egui::Stroke::new(size * 0.14, col));
            seg(p(-0.16, 0.4), p(0.55, -0.42), egui::Stroke::new(size * 0.14, col));
        }
        IconKind::Warn => {
            poly(vec![p(0.0, -0.62), p(0.62, 0.52), p(-0.62, 0.52)], egui::Color32::TRANSPARENT, s);
            seg(p(0.0, -0.2), p(0.0, 0.18), egui::Stroke::new(size * 0.12, col));
            painter.circle_filled(p(0.0, 0.38), 0.08 * u, col);
        }
        IconKind::Sun => {
            painter.circle_filled(p(0.0, 0.0), 0.3 * u, col);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (dx, dy) = (a.cos(), a.sin());
                seg(p(dx * 0.48, dy * 0.48), p(dx * 0.75, dy * 0.75), egui::Stroke::new(size * 0.1, col));
            }
        }
        IconKind::Moon => {
            painter.circle_filled(p(-0.08, 0.08), 0.62 * u, col);
            painter.circle_filled(p(0.22, -0.18), 0.52 * u, bg);
        }
        IconKind::ChevronLeft => {
            seg(p(0.25, -0.5), p(-0.3, 0.0), egui::Stroke::new(size * 0.13, col));
            seg(p(-0.3, 0.0), p(0.25, 0.5), egui::Stroke::new(size * 0.13, col));
        }
        IconKind::ChevronRight => {
            seg(p(-0.25, -0.5), p(0.3, 0.0), egui::Stroke::new(size * 0.13, col));
            seg(p(0.3, 0.0), p(-0.25, 0.5), egui::Stroke::new(size * 0.13, col));
        }
        IconKind::WinMin => {
            seg(p(-0.45, 0.0), p(0.45, 0.0), egui::Stroke::new(size * 0.11, col));
        }
        IconKind::WinMax => {
            painter.rect_stroke(egui::Rect::from_min_max(p(-0.42, -0.42), p(0.42, 0.42)), 1.5, egui::Stroke::new(size * 0.1, col), egui::StrokeKind::Inside);
        }
        IconKind::WinRestore => {
            painter.rect_stroke(egui::Rect::from_min_max(p(-0.42, -0.15), p(0.2, 0.48)), 1.5, egui::Stroke::new(size * 0.1, col), egui::StrokeKind::Inside);
            painter.rect_stroke(egui::Rect::from_min_max(p(-0.2, -0.48), p(0.42, 0.15)), 1.5, egui::Stroke::new(size * 0.1, col), egui::StrokeKind::Inside);
        }
        IconKind::Info => {
            painter.circle_stroke(p(0.0, 0.0), 0.66 * u, s);
            painter.circle_filled(p(0.0, -0.30), 0.10 * u, col);
            painter.rect_filled(egui::Rect::from_min_max(p(-0.08, -0.04), p(0.08, 0.40)), 0.08 * u, col);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnMode {
    Primary,
    Secondary,
    Danger,
    Ghost,
    Amber,
}

/// Pointer-only button with a painted coloured icon. Fixed 38px height so
/// every action in the app has the same, generous hit area.
pub fn painted_button(
    ui: &mut Ui,
    icon: Option<IconKind>,
    icon_color: egui::Color32,
    label: &str,
    mode: BtnMode,
    pal: &Palette,
) -> bool {
    painted_button_h(ui, icon, icon_color, label, mode, pal, 38.0)
}

pub fn painted_button_h(
    ui: &mut Ui,
    icon: Option<IconKind>,
    icon_color: egui::Color32,
    label: &str,
    mode: BtnMode,
    pal: &Palette,
    height: f32,
) -> bool {
    painted_button_inner(ui, icon, icon_color, label, mode, pal, height, true)
}

pub fn painted_button_inner_resp(
    ui: &mut Ui,
    icon: Option<IconKind>,
    icon_color: egui::Color32,
    label: &str,
    mode: BtnMode,
    pal: &Palette,
    height: f32,
    enabled: bool,
) -> egui::Response {
    let font = egui::FontId::proportional(T_BUTTON);
    let amber_text = if pal.dark { egui::Color32::from_rgb(32, 20, 5) } else { egui::Color32::WHITE };
    let (mut text_col, mut fill, stroke_col, mut icon_col) = match mode {
        BtnMode::Primary => (pal.accent_text, pal.accent, egui::Stroke::NONE.color, pal.accent_text),
        BtnMode::Secondary => (pal.text, pal.card, pal.border, icon_color),
        BtnMode::Danger => (pal.danger, pal.card, pal.danger, pal.danger),
        BtnMode::Ghost => (pal.text, egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT, icon_color),
        BtnMode::Amber => (amber_text, pal.warning, pal.warning, amber_text),
    };
    if !enabled || !ui.is_enabled() {
        fill = pal.border;
        text_col = pal.muted;
        icon_col = pal.muted;
    }
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), text_col);
    let text_w = galley.rect.width();
    let icon_w = if icon.is_some() { 30.0 } else { 0.0 };
    let width = (icon_w + text_w + 32.0).max(46.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    // Ghost buttons (e.g. Quit) are transparent at rest — give them a real
    // highlight fill on hover so the cursor target is obvious.
    let fill = if resp.hovered() && mode == BtnMode::Ghost && enabled { pal.border } else { fill };
    let stroke = egui::Stroke::new(1.0, stroke_col);
    ui.painter().rect(rect, 9.0, fill, stroke, egui::StrokeKind::Inside);
    if resp.hovered() && mode != BtnMode::Ghost {
        ui.painter()
            .rect_filled(rect, 9.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 16));
    }
    let content_w = icon_w + text_w;
    let mut x = rect.center().x - content_w / 2.0;
    if let Some(kind) = icon {
        paint_icon(ui.painter(), egui::pos2(x + 11.0, rect.center().y), 20.0, kind, icon_col, fill);
        x += icon_w;
    }
    ui.painter().text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        text_col,
    );
    resp
}

pub fn painted_button_inner(
    ui: &mut Ui,
    icon: Option<IconKind>,
    icon_color: egui::Color32,
    label: &str,
    mode: BtnMode,
    pal: &Palette,
    height: f32,
    enabled: bool,
) -> bool {
    painted_button_inner_resp(ui, icon, icon_color, label, mode, pal, height, enabled).clicked()
}

pub fn painted_button_h_resp(
    ui: &mut Ui,
    icon: Option<IconKind>,
    icon_color: egui::Color32,
    label: &str,
    mode: BtnMode,
    pal: &Palette,
    height: f32,
) -> egui::Response {
    painted_button_inner_resp(ui, icon, icon_color, label, mode, pal, height, true)
}

/// Vertical-only drag numeric box: drag up/down to change the value
/// (8px of vertical travel per unit, for fine control). Horizontal
/// movement is ignored, unlike egui's DragValue. Double-click (not
/// single) switches to text entry.
pub fn vertical_drag_value(ui: &mut Ui, id_salt: &str, value: &mut i32, min: i32, max: i32, pal: &Palette) -> bool {
    let id = ui.make_persistent_id(id_salt);
    // Click-to-type editing mode (like DragValue): Enter/click-away commits
    // (clamped to range), Esc cancels.
    let editing = ui.data_mut(|d| *d.get_temp_mut_or_insert_with::<bool>(id.with("editing"), move || false));
    if editing {
        let init_text = value.to_string();
        let mut buf = ui.data_mut(|d| d.get_temp_mut_or_insert_with::<String>(id.with("text"), move || init_text.clone()).clone());
        let resp = ui.add(
            TextEdit::singleline(&mut buf)
                .desired_width(64.0)
                .font(egui::FontId::proportional(16.0)),
        );
        ui.data_mut(|d| {
            *d.get_temp_mut_or_insert_with::<String>(id.with("text"), move || String::new()) = buf.clone();
        });
        let focus_pending = ui.data_mut(|d| *d.get_temp_mut_or_insert_with::<bool>(id.with("focus"), move || false));
        if focus_pending {
            resp.request_focus();
            ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with::<bool>(id.with("focus"), move || false) = false;
            });
        }
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let mut changed = false;
        if enter || resp.lost_focus() {
            if !escape {
                if let Ok(parsed) = buf.trim().parse::<i32>() {
                    let clamped = parsed.clamp(min, max);
                    if clamped != *value {
                        *value = clamped;
                        changed = true;
                    }
                }
            }
            ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with::<bool>(id.with("editing"), move || false) = false;
            });
        }
        return changed;
    }
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(64.0, 30.0), Sense::click_and_drag());
    let mut changed = false;
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if resp.dragged() {
        let mut acc = ui.data_mut(|d| *d.get_temp_mut_or_insert_with::<f32>(id, move || 0.0));
        acc += -resp.drag_delta().y;
        let step = 8.0;
        while acc >= step {
            if *value < max {
                *value += 1;
                changed = true;
            }
            acc -= step;
        }
        while acc <= -step {
            if *value > min {
                *value -= 1;
                changed = true;
            }
            acc += step;
        }
        ui.data_mut(|d| {
            *d.get_temp_mut_or_insert_with::<f32>(id, move || 0.0) = acc;
        });
    }
    ui.painter().rect(rect, 6.0, pal.input, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        value.to_string(),
        egui::FontId::proportional(16.0),
        pal.text,
    );
    if resp.double_clicked() {
        ui.data_mut(|d| {
            *d.get_temp_mut_or_insert_with::<bool>(id.with("editing"), move || false) = true;
            *d.get_temp_mut_or_insert_with::<String>(id.with("text"), move || String::new()) = value.to_string();
            *d.get_temp_mut_or_insert_with::<bool>(id.with("focus"), move || false) = true;
        });
    }
    changed
}

/// Date entry used everywhere a date is typed: single click opens
/// the egui_extras date picker popup; double-click switches to
/// manual text entry (Enter/click-away commits and switches back).
/// Storage stays the existing text + `DateFormat` in both modes;
/// an unparsable/empty text shows `fallback` in the picker.
fn date_input(ui: &mut Ui, id_salt: &str, text: &mut String, fmt: DateFormat, fallback: NaiveDate, enabled: bool) {
    let id = ui.make_persistent_id(id_salt);
    let typing = ui.data_mut(|d| *d.get_temp_mut_or_insert_with::<bool>(id.with("typing"), || false));
    ui.add_enabled_ui(enabled, |ui| {
        if typing {
            let resp = ui.add(TextEdit::singleline(text).desired_width(110.0));
            let focus_pending = ui.data_mut(|d| *d.get_temp_mut_or_insert_with::<bool>(id.with("focus"), || false));
            if focus_pending {
                resp.request_focus();
                ui.data_mut(|d| *d.get_temp_mut_or_insert_with::<bool>(id.with("focus"), || false) = false);
            }
            if resp.lost_focus() {
                ui.data_mut(|d| *d.get_temp_mut_or_insert_with::<bool>(id.with("typing"), || false) = false);
            }
        } else {
            let current = fmt.parse(text).ok().flatten().unwrap_or(fallback);
            let mut jd = jiff::civil::date(current.year() as i16, current.month() as i8, current.day() as i8);
            let before = jd;
            let resp = ui.add(egui_extras::DatePickerButton::new(&mut jd).format(fmt.pattern()).id_salt(id_salt).show_icon(false));
            if resp.double_clicked() {
                ui.data_mut(|d| {
                    *d.get_temp_mut_or_insert_with::<bool>(id.with("typing"), || false) = true;
                    *d.get_temp_mut_or_insert_with::<bool>(id.with("focus"), || false) = true;
                });
            }
            if jd != before {
                if let Some(nd) = NaiveDate::from_ymd_opt(jd.year() as i32, jd.month() as u32, jd.day() as u32) {
                    *text = fmt.format_date(nd);
                }
            }
        }
    });
}

pub fn switch(ui: &mut Ui, value: &mut bool, pal: &Palette) -> bool {
    switch_with_color(ui, value, pal, pal.success)
}

pub fn switch_with_color(ui: &mut Ui, value: &mut bool, pal: &Palette, on_color: egui::Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(46.0, 26.0), Sense::click());
    if resp.clicked() {
        *value = !*value;
        return true;
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let on = *value;
    let fill = if on { on_color } else { pal.border };
    ui.painter().rect_filled(rect, 13.0, fill);
    let knob_c = egui::pos2(
        if on { rect.right() - 13.0 } else { rect.left() + 13.0 },
        rect.center().y,
    );
    ui.painter().circle_filled(knob_c, 10.0, egui::Color32::WHITE);
    false
}

pub fn big_button(
    ui: &mut Ui,
    icon: Option<IconKind>,
    icon_color: egui::Color32,
    text: &str,
    primary: bool,
    danger: bool,
    pal: &Palette,
    size: egui::Vec2,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let clicked = resp.clicked();
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let fill = if primary { pal.accent } else if danger { pal.danger } else { pal.card };
    let stroke = egui::Stroke::new(1.0, pal.border);
    ui.painter().rect(rect, 10.0, fill, stroke, egui::StrokeKind::Inside);
    let text_col = if danger { egui::Color32::WHITE } else if primary { pal.accent_text } else { pal.text };
    let icon_col = if danger { egui::Color32::WHITE } else if primary { pal.accent_text } else { icon_color };
    let font = egui::FontId::proportional(18.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), text_col);
    let total_w = galley.rect.width() + if icon.is_some() { 32.0 } else { 0.0 };
    let mut x = rect.center().x - total_w / 2.0;
    if let Some(kind) = icon {
        paint_icon(ui.painter(), egui::pos2(x + 12.0, rect.center().y), 24.0, kind, icon_col, fill);
        x += 32.0;
    }
    ui.painter().text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, text, font, text_col);
    clicked
}

pub fn screen_title(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(RichText::new(text).size(T_TITLE).strong().color(pal.text));
}

pub fn section_label(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(T_SECTION).strong().color(pal.muted));
}

pub fn nav_icon_color(kind: IconKind, pal: &Palette) -> egui::Color32 {
    match kind {
        IconKind::Clock => pal.warning,
        IconKind::Sliders => pal.accent,
        IconKind::Hourglass => pal.magenta,
        IconKind::Stopwatch => pal.violet,
        IconKind::Gear => pal.success,
        IconKind::Info => pal.muted,
        k => {
            let _ = k;
            pal.accent
        }
    }
}

pub fn nav_item(ui: &mut Ui, icon: IconKind, icon_color: egui::Color32, label: &str, selected: bool, pal: &Palette) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 40.0), Sense::click());
    let clicked = resp.clicked();
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let fill = if selected {
        pal.accent_soft()
    } else if resp.hovered() {
        pal.card
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 10.0, fill);
    paint_icon(ui.painter(), egui::pos2(rect.left() + 30.0, rect.center().y), 24.0, icon, icon_color, fill);
    let tcol = if selected { pal.text } else { pal.muted };
    ui.painter().text(egui::pos2(rect.left() + 58.0, rect.center().y), egui::Align2::LEFT_CENTER, label.to_owned(), egui::FontId::proportional(16.0), tcol);
    clicked
}

pub const NAV_ITEMS: [(Tab, IconKind, &str); 6] = [
    (Tab::Alarms, IconKind::Clock, s::ALARMS),
    (Tab::Profiles, IconKind::Sliders, s::PROFILES),
    (Tab::Countdown, IconKind::Hourglass, s::COUNTDOWN),
    (Tab::Stopwatch, IconKind::Stopwatch, s::STOPWATCH),
    (Tab::Settings, IconKind::Gear, s::SETTINGS),
    (Tab::About, IconKind::Info, s::ABOUT),
];

/// Square icon-only button with hover fill.
pub fn glyph_button(ui: &mut Ui, icon: IconKind, color: egui::Color32, pal: &Palette, size: f32, tooltip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let clicked = resp.clicked();
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    // Always looks like a button at rest (card fill + border), not just on hover.
    let fill = if hovered { pal.border } else { pal.card };
    ui.painter().rect(rect, 8.0, fill, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
    paint_icon(ui.painter(), rect.center(), size * 0.62, icon, color, fill);
    if hovered {
        resp.on_hover_text(tooltip);
    }
    clicked
}

/// Windows-style caption button (minimize / maximize / restore / close) for
/// the custom title bar. Close gets the standard red hover.
pub fn window_control_button(ui: &mut Ui, icon: IconKind, pal: &Palette, is_close: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(46.0, 32.0), Sense::click());
    let clicked = resp.clicked();
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hover_fill = if is_close {
        egui::Color32::from_rgb(232, 17, 35)
    } else if pal.dark {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 28)
    } else {
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 18)
    };
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, hover_fill);
    }
    let glyph_col = if is_close && resp.hovered() { egui::Color32::WHITE } else { pal.titlebar_text };
    paint_icon(ui.painter(), rect.center(), 17.0, icon, glyph_col, hover_fill);
    clicked
}

// ---------------- helpers ----------------

pub fn format_hms(total_secs: f64) -> String {
    let s = total_secs.max(0.0) as i64;
    let (d, rem) = (s / 86400, s % 86400);
    let (h, rem) = (rem / 3600, rem % 3600);
    let (m, sec) = (rem / 60, rem % 60);
    if d > 0 {
        format!("{}d {:02}:{:02}:{:02}", d, h, m, sec)
    } else {
        format!("{:02}:{:02}:{:02}", h, m, sec)
    }
}

pub fn format_stopwatch(secs: f64) -> String {
    let centis = (secs * 100.0) as i64;
    format!("{}.{:02}", format_hms(centis as f64 / 100.0), centis % 100)
}

fn parse_date_text(s: &str, fmt: DateFormat) -> Result<Option<NaiveDate>, String> {
    fmt.parse(s).map_err(|e| format!("{e} or leave empty"))
}

/// Natural width of an alarm card (measured text + switch + buttons + the
/// 16px card padding on both sides), used to size all cards in a tab to
/// the widest card's width.
pub fn alarm_card_width(
    ui: &Ui,
    app: &App,
    alarm: &Alarm,
    group_name: &str,
    profile_name: &str,
    missing: bool,
    single_line: bool,
    now: NaiveDateTime,
) -> f32 {
    let painter = ui.painter();
    let text_w = |s: &str, size: f32| painter.layout_no_wrap(s.to_owned(), egui::FontId::proportional(size), egui::Color32::WHITE).rect.width();
    let use24 = app.uses_24();
    let df = app.data.settings.date_format;
    let btn_w = |label: &str| (30.0 + text_w(label, T_BUTTON) + 32.0).max(46.0);
    let buttons_w = btn_w(s::EDIT) + btn_w(s::CLONE) + btn_w("Skip") + 38.0 + LIST_MARGIN * 3.0;
    let info_w = if single_line {
        let joined = format!(
            "{} · {} · {} · {}",
            display_label(&alarm.label),
            alarm.schedule_text(use24, df),
            group_name,
            profile_name
        );
        46.0 + LIST_MARGIN + text_w(&format_time_of_day(alarm.hour, alarm.minute, use24), T_BODY) + LIST_MARGIN + text_w(&joined, T_BODY)
            + if missing { 18.0 + LIST_MARGIN } else { 0.0 }
    } else {
        let time_w = text_w(&format_time_of_day(alarm.hour, alarm.minute, use24), 22.0);
        let mut col_w = text_w(&display_label(&alarm.label), T_BODY)
            .max(text_w(&alarm.schedule_text(use24, df), T_BODY))
            .max(text_w(&next_label(alarm, app, now), T_BODY))
            .max(text_w(&format!("{} · {}", group_name, profile_name), T_SMALL));
        if missing {
            col_w = col_w.max(18.0 + LIST_MARGIN + text_w(s::MISSING_SOUND, T_SMALL));
        }
        46.0 + LIST_MARGIN + time_w + LIST_MARGIN + col_w
    };
    info_w.max(buttons_w) + LIST_MARGIN * 2.0
}

pub fn next_label(alarm: &Alarm, app: &App, now: NaiveDateTime) -> String {
    if !app.data.effectively_enabled(alarm) {
        return "disabled".to_string();
    }
    let Some(nxt) = alarm.next_after(now) else {
        return "no future occurrence".to_string();
    };
    let time = format_time_of_day(nxt.hour() as u8, nxt.minute() as u8, app.uses_24());
    let day = if nxt.date() == now.date() {
        "today".to_string()
    } else if nxt.date() == now.date() + Duration::days(1) {
        "tomorrow".to_string()
    } else {
        app.data.settings.date_format.format_date(nxt.date())
    };
    let mut s = format!("{} {} · {}", day, time, format_until(now, nxt));
    if alarm.skip_next {
        s.push_str(&format!(" · ({})", s::SKIPPED));
    }
    s
}

// ---------------- alarm draft (add/edit form) ----------------

#[derive(Debug, Clone)]
pub struct AlarmDraft {
    pub editing_id: Option<String>,
    pub label: String,
    pub hour: u8,
    pub minute: u8,
    pub kind: usize, // 0 once, 1 daily, 2 weekly, 3 monthly, 4 yearly, 5 every-min, 6 every-hours
    pub date_text: String,
    pub mask: u8,
    pub month_day: u8,
    pub year_month: u8,
    pub year_day: u8,
    pub interval: u32,
    pub group_id: String,
    pub profile_id: String,
    pub series: bool,
    pub series_end_hour: u8,
    pub series_end_minute: u8,
    pub series_step: u32,
}

pub const KIND_LABELS: [&str; 7] = [
    s::ONCE,
    s::DAILY,
    s::WEEKLY,
    s::MONTHLY,
    s::YEARLY,
    s::EVERY_MINUTES,
    s::EVERY_HOURS,
];

impl AlarmDraft {
    pub fn new_for(app: &App) -> Self {
        let group_id = app
            .selected_group
            .clone()
            .or_else(|| app.data.settings.last_group_id.clone())
            .filter(|id| app.data.group_by_id(id).is_some())
            .or_else(|| app.data.groups.first().map(|g| g.id.clone()))
            .unwrap_or_default();
        let profile_id = app
            .data
            .settings
            .last_profile_id
            .clone()
            .filter(|id| app.data.profile_by_id(id).is_some())
            .or_else(|| app.data.profiles.first().map(|p| p.id.clone()))
            .unwrap_or_default();
        let now_t = now();
        Self {
            editing_id: None,
            label: String::new(),
            hour: now_t.hour() as u8,
            minute: now_t.minute() as u8,
            kind: 0,
            date_text: String::new(),
            mask: 0b0011111, // Mon-Fri
            month_day: 1,
            year_month: 1,
            year_day: 1,
            interval: 10,
            group_id,
            profile_id,
            series: false,
            series_end_hour: 7,
            series_end_minute: 30,
            series_step: 10,
        }
    }

    pub fn from_alarm(app: &App, alarm: &Alarm) -> Self {
        let mut d = Self::new_for(app);
        d.editing_id = Some(alarm.id.clone());
        d.label = alarm.label.clone();
        d.hour = alarm.hour;
        d.minute = alarm.minute;
        d.group_id = alarm.group_id.clone();
        d.profile_id = alarm.profile_id.clone();
        d.series = false;
        match &alarm.schedule {
            Schedule::Once { date } => {
                d.kind = 0;
                d.date_text = date.map(|x| app.data.settings.date_format.format_date(x)).unwrap_or_default();
            }
            Schedule::Daily => d.kind = 1,
            Schedule::Weekly { days_mask } => {
                d.kind = 2;
                d.mask = *days_mask;
            }
            Schedule::Monthly { day } => {
                d.kind = 3;
                d.month_day = *day;
            }
            Schedule::Yearly { month, day } => {
                d.kind = 4;
                d.year_month = *month;
                d.year_day = *day;
            }
            Schedule::EveryMinutes { interval_minutes, .. } => {
                d.kind = 5;
                d.interval = *interval_minutes;
            }
            Schedule::EveryHours { interval_hours, .. } => {
                d.kind = 6;
                d.interval = *interval_hours;
            }
        }
        d
    }

    pub fn build_schedule(&self, date_format: DateFormat) -> Result<Schedule, String> {
        Ok(match self.kind {
            0 => Schedule::Once { date: parse_date_text(&self.date_text, date_format)? },
            1 => Schedule::Daily,
            2 => {
                if self.mask == 0 {
                    return Err("Pick at least one weekday".to_string());
                }
                Schedule::Weekly { days_mask: self.mask }
            }
            3 => Schedule::Monthly { day: self.month_day.clamp(1, 31) },
            4 => Schedule::Yearly {
                month: self.year_month.clamp(1, 12),
                day: self.year_day.clamp(1, 31),
            },
            5 => Schedule::EveryMinutes { interval_minutes: self.interval.max(1), anchor: now() },
            _ => Schedule::EveryHours { interval_hours: self.interval.max(1), anchor: now() },
        })
    }
}

// ---------------- profile draft ----------------

#[derive(Debug, Clone)]
pub struct ProfileDraft {
    pub editing_id: Option<String>,
    pub name: String,
    pub kind: usize, // index into SOUND_KINDS
    pub path_text: String,
    pub args_text: String,
    pub volume: u8,
    pub force_system_volume: bool,
    pub force_volume_percent: u8,
    pub loop_sound: bool,
    pub max_play_minutes: u32,
    pub snooze_minutes: u32,
    pub show_message: bool,
    pub open_main_ui: bool,
    pub wake_computer: bool,
    pub turn_monitor: bool,
    pub duck_others: bool,
    pub duck_percent: u8,
}

pub const SOUND_LABELS: [&str; 7] = [
    s::SYNTH_BEEP,
    s::SILENT,
    s::FILE,
    s::FOLDER_RANDOM,
    s::PLAYLIST,
    s::PROGRAM,
    s::URL,
];

impl ProfileDraft {
    pub fn from_profile(p: &Profile) -> Self {
        let (path_text, args_text) = match &p.sound {
            SoundSource::File(path) | SoundSource::FolderRandom(path) | SoundSource::PlaylistFile(path) => {
                (path.to_string_lossy().to_string(), String::new())
            }
            SoundSource::Program { path, args } => (path.clone(), args.clone()),
            SoundSource::Url { url } => (url.clone(), String::new()),
            _ => (String::new(), String::new()),
        };
        Self {
            editing_id: Some(p.id.clone()),
            name: p.name.clone(),
            kind: p.sound.kind_index(),
            path_text,
            args_text,
            volume: p.volume,
            force_system_volume: p.force_system_volume,
            force_volume_percent: p.force_volume_percent,
            loop_sound: p.loop_sound,
            max_play_minutes: p.max_play_minutes,
            snooze_minutes: p.snooze_minutes,
            show_message: p.show_message,
            open_main_ui: p.open_main_ui,
            wake_computer: p.wake_computer,
            turn_monitor: p.turn_monitor,
            duck_others: p.duck_others,
            duck_percent: p.duck_percent,
        }
    }

    pub fn new_empty() -> Self {
        let p = Profile::new("New profile");
        let mut d = Self::from_profile(&p);
        d.editing_id = None;
        d
    }

    pub fn to_profile(&self, id: String) -> Profile {
        let sound = match self.kind {
            0 => SoundSource::SynthesizedBeep,
            1 => SoundSource::Silent,
            2 => SoundSource::File(PathBuf::from(self.path_text.trim())),
            3 => SoundSource::FolderRandom(PathBuf::from(self.path_text.trim())),
            4 => SoundSource::PlaylistFile(PathBuf::from(self.path_text.trim())),
            5 => SoundSource::Program { path: self.path_text.trim().to_string(), args: self.args_text.trim().to_string() },
            _ => SoundSource::Url { url: self.path_text.trim().to_string() },
        };
        Profile {
            id,
            name: if self.name.trim().is_empty() { "Profile".to_string() } else { self.name.trim().to_string() },
            sound,
            volume: self.volume.min(100),
            force_system_volume: self.force_system_volume,
            force_volume_percent: self.force_volume_percent.min(100),
            loop_sound: self.loop_sound,
            max_play_minutes: self.max_play_minutes,
            snooze_minutes: self.snooze_minutes.max(1),
            show_message: self.show_message,
            open_main_ui: self.open_main_ui,
            wake_computer: self.wake_computer,
            turn_monitor: self.turn_monitor,
            duck_others: self.duck_others,
            duck_percent: self.duck_percent.min(100),
        }
    }
}

/// Custom overlay scrollbar drawn in the 16px right-margin gutter just
/// outside a scroll area: always visible while content overflows, never
/// faded/compacted by hover, draggable. `offset` is synced from egui's
/// scroll state and written back on drag (via vertical_scroll_offset).
pub fn draw_custom_scrollbar(
    ui: &mut Ui,
    area_id: &str,
    scroll_rect: egui::Rect,
    content_h: f32,
    state_offset: f32,
    offset: &mut f32,
    pal: &Palette,
) {
    let viewport_h = scroll_rect.height();
    let max_off = (content_h - viewport_h).max(0.0);
    *offset = state_offset.clamp(0.0, max_off);
    if max_off <= 0.5 || viewport_h < 56.0 {
        // Too small to draw a meaningful thumb (e.g. root parked at 1x1
        // behind the alarm popup) — also keeps clamp(28, viewport_h) sane.
        return;
    }
    let bar_pos = egui::pos2(scroll_rect.max.x + 5.0, scroll_rect.min.y);
    egui::Area::new(ui.make_persistent_id(area_id))
        .fixed_pos(bar_pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            let (track, resp) = ui.allocate_exact_size(egui::vec2(6.0, viewport_h), Sense::click_and_drag());
            let hovered = resp.hovered() || resp.dragged();
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let thumb_h = (viewport_h * viewport_h / content_h).clamp(28.0, viewport_h);
            if resp.dragged() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let denom = (viewport_h - thumb_h).max(1.0);
                    let ratio = ((p.y - track.min.y - thumb_h / 2.0) / denom).clamp(0.0, 1.0);
                    *offset = ratio * max_off;
                    ui.ctx().request_repaint();
                }
            }
            let ratio = if max_off > 0.0 { *offset / max_off } else { 0.0 };
            let thumb = egui::Rect::from_min_size(
                egui::pos2(track.min.x, track.min.y + ratio * (viewport_h - thumb_h)),
                egui::vec2(6.0, thumb_h),
            );
            ui.painter().rect_filled(track, 6.0, pal.input);
            ui.painter().rect_filled(thumb, 6.0, if hovered { pal.accent } else { pal.muted });
        });
}

/// Wrap a full section page in a scroll area with the custom overlay
/// scrollbar in the right margin, so long pages stay reachable at any
/// window height.
pub fn render_scrolled(ui: &mut Ui, tag: &str, offset: &mut f32, pal: &Palette, add_contents: impl FnOnce(&mut Ui)) -> egui::Rect {
    let scroll_rect = ui.available_rect_before_wrap();
    let out = ScrollArea::vertical()
        .auto_shrink(egui::Vec2b::new(false, false))
        .id_salt(tag)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .vertical_scroll_offset(*offset)
        .show(ui, |ui| add_contents(ui));
    draw_custom_scrollbar(
        ui,
        &format!("{tag}_scrollbar_area"),
        scroll_rect,
        out.content_size.y,
        out.state.clamped_offset().y,
        offset,
        pal,
    );
    scroll_rect
}

// ---------------- screens ----------------

impl App {
    fn sorted_alarm_ids(&self) -> Vec<String> {
        let now = now();
        let mut alarms: Vec<Alarm> = self
            .data
            .alarms
            .iter()
            .filter(|a| match &self.selected_group {
                None => true,
                Some(gid) => &a.group_id == gid,
            })
            .cloned()
            .collect();
        match self.data.settings.sort_mode {
            SortMode::Time => alarms.sort_by_key(|a| (a.hour, a.minute, a.seq)),
            SortMode::Label => alarms.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()).then(a.seq.cmp(&b.seq))),
            SortMode::Next => {
                let far = NaiveDateTime::parse_from_str("9999-01-01 00:00:00", "%Y-%m-%d %H:%M:%S").unwrap();
                alarms.sort_by_key(|a| (a.next_after(now).unwrap_or(far), a.seq));
            }
        }
        alarms.iter().map(|a| a.id.clone()).collect()
    }

    /// Invisible 8px resize grips on all window edges/corners (frameless
    /// windows get no OS resize handling from egui, so do it ourselves via
    /// OuterPosition/InnerSize viewport commands). Skipped when maximized.
    /// The top grip stops short of the caption buttons.
    pub fn render_resize_grips(&mut self, ui: &mut Ui) {
        let ctx_owned = ui.ctx().clone();
        let ctx = &ctx_owned;
        if ctx.input(|i| i.viewport().maximized).unwrap_or(false) {
            return;
        }
        let Some(outer) = ctx.input(|i| i.viewport().outer_rect) else { return };
        let w = outer.width();
        let h = outer.height();
        let grips: [(&str, egui::Pos2, egui::Vec2, egui::CursorIcon); 8] = [
            ("l", egui::pos2(0.0, 0.0), egui::vec2(8.0, h), egui::CursorIcon::ResizeHorizontal),
            ("r", egui::pos2(w - 8.0, 0.0), egui::vec2(8.0, h), egui::CursorIcon::ResizeHorizontal),
            ("t", egui::pos2(0.0, 0.0), egui::vec2((w - 150.0).max(0.0), 8.0), egui::CursorIcon::ResizeVertical),
            ("b", egui::pos2(0.0, h - 8.0), egui::vec2(w, 8.0), egui::CursorIcon::ResizeVertical),
            ("tl", egui::pos2(0.0, 0.0), egui::vec2(14.0, 14.0), egui::CursorIcon::ResizeNwSe),
            ("tr", egui::pos2(w - 14.0, 0.0), egui::vec2(14.0, 14.0), egui::CursorIcon::ResizeNeSw),
            ("bl", egui::pos2(0.0, h - 14.0), egui::vec2(14.0, 14.0), egui::CursorIcon::ResizeNeSw),
            ("br", egui::pos2(w - 14.0, h - 14.0), egui::vec2(14.0, 14.0), egui::CursorIcon::ResizeNwSe),
        ];
        for (kind, gpos, gsize, cursor) in grips {
            egui::Area::new(ui.make_persistent_id(("resize", kind)))
                .fixed_pos(gpos)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    let (_rect, resp) = ui.allocate_exact_size(gsize, Sense::drag());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(cursor);
                    }
                    if resp.dragged() {
                        let delta = resp.drag_delta();
                        let mut pos = outer.min;
                        let mut size = outer.size();
                        let right = outer.max.x;
                        let bottom = outer.max.y;
                        let has = |s: &str, sub: &str| s.contains(sub);
                        if has(kind, "l") {
                            pos.x += delta.x;
                            size.x -= delta.x;
                        }
                        if has(kind, "r") && !has(kind, "t") && !has(kind, "b") {
                            size.x += delta.x;
                        } else if kind == "tr" || kind == "br" {
                            size.x += delta.x;
                        }
                        if has(kind, "t") {
                            pos.y += delta.y;
                            size.y -= delta.y;
                        }
                        if has(kind, "b") {
                            size.y += delta.y;
                        }
                        size.x = size.x.max(320.0);
                        size.y = size.y.max(240.0);
                        if has(kind, "l") {
                            pos.x = right - size.x;
                        }
                        if has(kind, "t") {
                            pos.y = bottom - size.y;
                        }
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                    }
                });
        }
    }

    /// Place the real app icon image if loaded; returns false if the caller
    /// should fall back to the painted clock glyph.
    pub fn app_icon_image(&self, ui: &mut Ui, size: f32) -> bool {
        match &self.app_icon {
            Some(tex) => {
                ui.add(egui::Image::new((tex.id(), egui::vec2(size, size))));
                true
            }
            None => false,
        }
    }

    /// Like `app_icon_image`, but the painted icon is shifted by
    /// `offset` while its layout allocation stays put.
    pub fn app_icon_image_shifted(&self, ui: &mut Ui, size: f32, offset: egui::Vec2) -> bool {
        match &self.app_icon {
            Some(tex) => {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
                ui.painter().image(tex.id(), rect.translate(offset), egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                true
            }
            None => false,
        }
    }

    /// Custom VSCode-style title bar (the window is frameless): drag to move,
    /// double-click to maximize/restore, caption buttons at the right.
    /// Colors come from the palette (VSCode grey #3C3C3C dark / #F3F3F3 light).
    pub fn render_titlebar(&mut self, ui: &mut Ui, pal: &Palette) {
        // Remember the real bar height so overlays (sidebar strip) start below it.
        self.titlebar_height = ui.max_rect().height();
        let bar_rect = ui.max_rect();
        let drag = ui.interact(bar_rect, ui.make_persistent_id("titlebar_drag"), Sense::drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let cur = ui.ctx().input(|i| i.viewport().maximized).unwrap_or(false);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!cur));
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(crate::window_title(now(), self.uses_24(), self.data.settings.date_format))
                        .size(14.0)
                        .color(pal.titlebar_text),
                )
                .selectable(false),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if window_control_button(ui, IconKind::XIcon, pal, true) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                let cur_max = ui.ctx().input(|i| i.viewport().maximized).unwrap_or(false);
                let max_icon = if cur_max { IconKind::WinRestore } else { IconKind::WinMax };
                if window_control_button(ui, max_icon, pal, false) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!cur_max));
                }
                if window_control_button(ui, IconKind::WinMin, pal, false) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            });
        });
    }

    /// Thin vertical collapse/expand bar just *outside* the sidebar's right
    /// edge (in the main area's left margin gutter), spanning the sidebar's
    /// full height below the title bar. Pure overlay: it covers nothing —
    /// sidebar content ends at the divider, main content starts 16px later.
    pub fn render_sidebar_collapse_strip(&mut self, ui: &mut Ui, pal: &Palette) {
        let width = if self.data.settings.sidebar_collapsed { 72.0 } else { 220.0 };
        let vh = ui.ctx().input(|i| i.viewport().inner_rect.map(|r| r.height())).unwrap_or(600.0);
        let y0 = self.titlebar_height;
        let strip_h = (vh - y0).max(40.0);
        // Middle layer: above panels (Background), below dialog windows
        // (Foreground) — the strip stays visible but never covers pop-ups.
        egui::Area::new(ui.make_persistent_id("sidebar_collapse_strip"))
            .fixed_pos(egui::pos2(width, y0))
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(12.0, strip_h), Sense::click());
                let hovered = resp.hovered();
                let clicked = resp.clicked();
                if hovered {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let fill = if hovered { pal.accent } else { pal.border };
                ui.painter().rect_filled(rect, 0.0, fill);
                let chev = if self.data.settings.sidebar_collapsed {
                    IconKind::ChevronRight
                } else {
                    IconKind::ChevronLeft
                };
                paint_icon(ui.painter(), rect.center(), 16.0, chev, pal.muted, fill);
                resp.on_hover_text(if self.data.settings.sidebar_collapsed {
                    "Expand sidebar"
                } else {
                    "Collapse sidebar"
                });
                if clicked {
                    self.data.settings.sidebar_collapsed = !self.data.settings.sidebar_collapsed;
                    self.save_data();
                }
            });
    }

    fn render_sidebar_collapsed(&mut self, ui: &mut Ui, pal: &Palette) {
        // Match the expanded sidebar: icon center at Y=27 and
        // separator line at Y=54 (from titlebar bottom). Icon painted
        // 3px up (allocation unchanged); spacing before the separator
        // reduced by 7 so its allocation starts at 51 (center 54).
        let prev_spacing_y = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = prev_spacing_y - 7.0;
        ui.vertical_centered(|ui| {
            if !self.app_icon_image_shifted(ui, 36.0, egui::vec2(0.0, -3.0)) {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), Sense::click());
                paint_icon(ui.painter(), rect.center() + egui::vec2(0.0, -5.0), 34.0, IconKind::Clock, pal.warning, pal.panel);
            }
        });
        // +2 advance after the separator puts the first button top at
        // 69; 6px spacing between 44px buttons (step 50) then mirrors
        // the expanded nav centers (91/141/191/241/291/341).
        ui.spacing_mut().item_spacing.y = prev_spacing_y + 2.0;
        ui.separator();
        ui.spacing_mut().item_spacing.y = prev_spacing_y - 4.0;
        let mut chosen: Option<Tab> = None;
        ui.vertical_centered(|ui| {
            for (tab, icon, label) in NAV_ITEMS {
                let selected = self.tab == tab;
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), Sense::click());
                let hovered = resp.hovered();
                if resp.clicked() {
                    chosen = Some(tab);
                }
                if hovered {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    resp.on_hover_text(label);
                }
                let fill = if selected {
                    pal.accent_soft()
                } else if hovered {
                    pal.card
                } else {
                    egui::Color32::TRANSPARENT
                };
                ui.painter().rect_filled(rect, 10.0, fill);
                paint_icon(ui.painter(), rect.center(), 24.0, icon, nav_icon_color(icon, pal), fill);
            }
        });
        ui.spacing_mut().item_spacing.y = prev_spacing_y;
        if let Some(t) = chosen {
            self.tab = t;
        }
    }

    pub fn render_sidebar(&mut self, ui: &mut Ui, pal: &Palette) {
        if self.data.settings.sidebar_collapsed {
            self.render_sidebar_collapsed(ui, pal);
            return;
        }
        let now = now();
        // Tighten the gap above the separator by 11px: shrink the
        // item spacing for the header row's advance only, then restore
        // it for the separator and everything below.
        let prev_spacing_y = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = prev_spacing_y - 11.0;
        ui.horizontal(|ui| {
            // Icon painted 3px above its allocation: center =
            // 12 (top margin) - 3 + 18 (half of 36) = Y=27 from titlebar bottom.
            let icon_offset = egui::vec2(0.0, -3.0);
            if !self.app_icon_image_shifted(ui, 36.0, icon_offset) {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), Sense::click());
                paint_icon(ui.painter(), rect.center() + icon_offset, 34.0, IconKind::Clock, pal.warning, pal.panel);
            }
            // Name text painted with the same shift as the icon
            // (allocation unchanged, so nothing below moves).
            let font = egui::FontId::proportional(19.0);
            let galley = ui.painter().layout_no_wrap(s::APP_NAME.to_owned(), font, pal.text);
            let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
            ui.painter().galley(rect.min + icon_offset, galley, pal.text);
        });
        ui.spacing_mut().item_spacing.y = prev_spacing_y;
        ui.add(egui::Separator::default().spacing(14.0));
        let mut chosen: Option<Tab> = None;
        ui.vertical(|ui| {
            for (tab, icon, label) in NAV_ITEMS {
                if nav_item(ui, icon, nav_icon_color(icon, pal), label, self.tab == tab, pal) {
                    chosen = Some(tab);
                }
            }
        });
        if let Some(t) = chosen {
            self.tab = t;
        }
        ui.add_space(6.0);
        let next = self.data.soonest_next(now);
        let next_label_text = match &next {
            Some((_, id)) => self
                .data
                .alarms
                .iter()
                .find(|a| &a.id == id)
                .map(|a| display_label(&a.label))
                .unwrap_or_default(),
            None => String::new(),
        };
        egui::Frame::group(ui.style())
            .fill(pal.card)
            .stroke(egui::Stroke::new(1.0, pal.border))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(s::NEXT_ALARM.to_uppercase()).size(T_SECTION).strong().color(pal.muted)).selectable(false));
                match &next {
                    Some((when, _)) => {
                        ui.add(egui::Label::new(
                            RichText::new(format!(
                                "{} {}",
                                self.data.settings.date_format.format_date(when.date()),
                                format_time_of_day(when.hour() as u8, when.minute() as u8, self.uses_24())
                            ))
                            .size(16.0)
                            .strong()
                            .color(pal.text),
                        ).selectable(false));
                        ui.add(egui::Label::new(RichText::new(format_until(now, *when)).size(T_SMALL).color(pal.muted)).selectable(false));
                        if !next_label_text.is_empty() {
                            ui.add(egui::Label::new(RichText::new(next_label_text.clone()).size(T_SMALL).color(pal.muted)).selectable(false));
                        }
                    }
                    None => {
                        ui.add(egui::Label::new(RichText::new(s::NO_UPCOMING_ALARMS).size(T_SMALL).color(pal.muted)).selectable(false));
                    }
                }
            });
    }

    pub fn render_alarms(&mut self, ui: &mut Ui) {
        let pal = self.palette();
        // ---- group tabs ----
        ui.horizontal_wrapped(|ui| {
            let all_mode = if self.selected_group.is_none() { BtnMode::Primary } else { BtnMode::Secondary };
            if painted_button_h(ui, None, pal.accent, "All", all_mode, &pal, 36.0) {
                self.selected_group = None;
            }
            let prev_pill_rects = std::mem::take(&mut self.group_pill_rects);
            let mut group_drop_pending: Option<String> = None;
            let groups: Vec<Group> = self.data.groups.clone();
            for g in &groups {
                // Inline rename: double-click a tab to edit it in place
                // (Enter or click-away commits, Esc cancels).
                if self.renaming_group.as_deref() == Some(g.id.as_str()) {
                    let resp = ui.add(TextEdit::singleline(&mut self.rename_group_text).desired_width(150.0));
                    if self.rename_focus_pending {
                        resp.request_focus();
                        self.rename_focus_pending = false;
                    }
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    if enter || resp.lost_focus() {
                        if !escape {
                            let name = self.rename_group_text.trim().to_string();
                            if !name.is_empty() {
                                if let Some(stored) = self.data.groups.iter_mut().find(|x| x.id == g.id) {
                                    stored.name = name;
                                }
                                self.save_data();
                            }
                        } else {
                            self.rename_group_text = g.name.clone();
                        }
                        self.renaming_group = None;
                    }
                    continue;
                }
                // Drag to reorder (previous frame's pill rect; the
                // "All" pill is not a group and never moves).
                if let Some(prev_rect) = prev_pill_rects.get(&g.id).copied() {
                    let dresp = ui.interact(prev_rect, ui.make_persistent_id(("group_drag", g.id.clone())), egui::Sense::drag());
                    if dresp.drag_started() {
                        self.dragging_group = Some(g.id.clone());
                    }
                    if self.dragging_group.as_deref() == Some(g.id.as_str()) {
                        if let Some(p) = dresp.interact_pointer_pos() {
                            self.group_drag_pointer = Some(p);
                        }
                        if dresp.drag_stopped() {
                            group_drop_pending = Some(g.id.clone());
                        }
                    }
                }
                let label = g.name.clone();
                let mode = if g.enabled {
                    BtnMode::Amber
                } else if self.selected_group.as_deref() == Some(g.id.as_str()) {
                    BtnMode::Primary
                } else {
                    BtnMode::Secondary
                };
                let resp = painted_button_h_resp(ui, None, pal.accent, &label, mode, &pal, 36.0);
                if resp.clicked() {
                    self.selected_group = Some(g.id.clone());
                    self.rename_group_text = g.name.clone();
                }
                if resp.double_clicked() {
                    self.renaming_group = Some(g.id.clone());
                    self.rename_group_text = g.name.clone();
                    self.rename_focus_pending = true;
                }
                self.group_pill_rects.insert(g.id.clone(), resp.rect);
                if self.dragging_alarm.is_some() {
                    if let Some(p) = self.drag_pointer {
                        if resp.rect.contains(p) {
                            ui.painter().rect_stroke(resp.rect, 9.0, egui::Stroke::new(2.0, pal.accent), egui::StrokeKind::Inside);
                        }
                    }
                }
            }
            // Group reorder: insertion indicator while dragging,
            // apply on drop (nearest boundary between pills).
            if let Some(drag_id) = self.dragging_group.clone() {
                let reduced_ids: Vec<String> = self.data.groups.iter().filter(|g| g.id != drag_id).map(|g| g.id.clone()).collect();
                let mut bounds: Vec<(usize, egui::Pos2, egui::Rect)> = Vec::new();
                for (i, gid) in reduced_ids.iter().enumerate() {
                    if let Some(r) = self.group_pill_rects.get(gid) {
                        bounds.push((i, egui::pos2(r.min.x, r.center().y), *r));
                    }
                }
                if let Some(last_id) = reduced_ids.last() {
                    if let Some(r) = self.group_pill_rects.get(last_id) {
                        bounds.push((reduced_ids.len(), egui::pos2(r.max.x, r.center().y), *r));
                    }
                }
                if let Some(p) = self.group_drag_pointer {
                    if let Some((_, bp, br)) = bounds.iter().min_by_key(|(_, bp, _)| ((*bp - p).length_sq() * 1000.0) as i64) {
                        ui.painter().line_segment([egui::pos2(bp.x, br.min.y), egui::pos2(bp.x, br.max.y)], egui::Stroke::new(2.0, pal.accent));
                    }
                }
                if let Some(drop_id) = group_drop_pending.take() {
                    self.dragging_group = None;
                    let pointer = self.group_drag_pointer.take();
                    if let Some(p) = pointer {
                        let target = bounds.iter().min_by_key(|(_, bp, _)| ((*bp - p).length_sq() * 1000.0) as i64).map(|(i, _, _)| *i);
                        if let Some(target) = target {
                            if let Some(pos) = self.data.groups.iter().position(|g| g.id == drop_id) {
                                let group = self.data.groups.remove(pos);
                                let idx = target.min(self.data.groups.len());
                                self.data.groups.insert(idx, group);
                                self.save_data();
                            }
                        }
                    }
                }
            }
            if glyph_button(ui, IconKind::Plus, pal.success, &pal, 38.0, s::NEW_GROUP) {
                self.show_new_group = !self.show_new_group;
            }
            if let Some(gid) = self.selected_group.clone() {
                if glyph_button(ui, IconKind::Trash, pal.danger, &pal, 38.0, "Delete group") {
                    self.confirm_delete_group = Some(gid.clone());
                }
            }
        });
        if let Some(gid) = self.dragging_group.clone() {
            if let Some(p) = self.group_drag_pointer {
                if let Some(g) = self.data.groups.iter().find(|x| x.id == gid) {
                    let ghost_name = g.name.clone();
                    egui::Area::new(ui.make_persistent_id("group_drag_ghost"))
                        .fixed_pos(p + egui::vec2(14.0, 14.0))
                        .order(egui::Order::Foreground)
                        .show(ui.ctx(), |ui| {
                            egui::Frame::group(ui.style()).fill(pal.card).stroke(egui::Stroke::new(1.0, pal.accent)).show(ui, |ui| {
                                ui.label(ghost_name);
                            });
                        });
                }
            }
        }
        if self.show_new_group {
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut self.new_group_name).hint_text("Group name"));
                if painted_button(ui, Some(IconKind::Plus), pal.accent_text, s::ADD, BtnMode::Primary, &pal) {
                    let name = self.new_group_name.trim().to_string();
                    if !name.is_empty() {
                        let g = Group { id: new_id(), name: name.clone(), enabled: true };
                        self.data.groups.push(g.clone());
                        self.selected_group = Some(g.id.clone());
                        self.rename_group_text = name.clone();
                        self.new_group_name.clear();
                        self.show_new_group = false;
                        self.set_status(format!("Group '{name}' created"));
                        self.save_data();
                    }
                }
            });
        }

        // ---- toolbar ----
        ui.horizontal(|ui| {
            // Activate-group toggle lives here, left of Add alarm (accent
            // blue, distinct from the green per-alarm toggles on the cards).
            if let Some(gid) = self.selected_group.clone() {
                if let Some(mut group) = self.data.groups.iter().find(|g| g.id == gid).cloned() {
                    let mut enabled = group.enabled;
                    if switch_with_color(ui, &mut enabled, &pal, pal.warning) {
                        group.enabled = enabled;
                        if let Some(stored) = self.data.groups.iter_mut().find(|g| g.id == gid) {
                            stored.enabled = enabled;
                        }
                        self.wake_attempted_for = None;
                        self.save_data();
                    }
                    ui.label(s::GROUP_ENABLED);
                }
            }
            if painted_button(ui, Some(IconKind::Plus), pal.accent_text, &format!("{} alarm", s::ADD), BtnMode::Primary, &pal) {
                self.draft = Some(AlarmDraft::new_for(self));
            }
            ui.add_space(10.0);
            ui.label(s::ARRANGE_BY);
            let sort_label = match self.data.settings.sort_mode {
                SortMode::Time => s::BY_TIME,
                SortMode::Label => s::BY_LABEL,
                SortMode::Next => s::BY_NEXT,
            };
            ComboBox::from_id_salt("sort_mode")
                .selected_text(sort_label)
                .show_ui(ui, |ui| {
                    if ui.selectable_value(&mut self.data.settings.sort_mode, SortMode::Time, s::BY_TIME).clicked()
                        || ui.selectable_value(&mut self.data.settings.sort_mode, SortMode::Label, s::BY_LABEL).clicked()
                        || ui.selectable_value(&mut self.data.settings.sort_mode, SortMode::Next, s::BY_NEXT).clicked()
                    {
                        self.save_data();
                    }
                });
            if ui.checkbox(&mut self.data.settings.single_line, s::SINGLE_LINE).changed() {
                self.save_data();
            }
        });
        // Exact 1px divider line (egui's Separator widget allocates padding
        // below its line based on item spacing, which stacked on the 16px
        // top space and made the gap above the first card ~26px).
        ui.spacing_mut().item_spacing.y = 0.0;
        {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, pal.border);
        }

        // ---- list ----
        let ids = self.sorted_alarm_ids();
        if ids.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(48.0);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(84.0, 84.0), Sense::click());
                paint_icon(ui.painter(), rect.center(), 76.0, IconKind::Clock, pal.warning, pal.bg);
                ui.add_space(10.0);
                ui.label(RichText::new("No alarms yet").size(T_TITLE).strong().color(pal.text));
                ui.add_space(6.0);
                ui.label(RichText::new("Create your first alarm — or use “Create a series”").color(pal.muted));
                ui.label(RichText::new("in the editor to make a wake-up cluster.").color(pal.muted));
                ui.add_space(18.0);
                if painted_button(ui, Some(IconKind::Plus), pal.accent_text, "Create your first alarm", BtnMode::Primary, &pal) {
                    self.draft = Some(AlarmDraft::new_for(self));
                }
            });
            return;
        }
        let now = now();
        let use24 = self.uses_24();
        let profiles: HashMap<String, Profile> = self.data.profiles.iter().map(|p| (p.id.clone(), p.clone())).collect();
        let groups: HashMap<String, Group> = self.data.groups.iter().map(|g| (g.id.clone(), g.clone())).collect();
        let date_fmt = self.data.settings.date_format;
        let single_line = self.data.settings.single_line;

        // Exact 16px from the separator to the first card: kill the central
        // layout's automatic item spacing above the scroll area (it stacked
        // 10px on top of the list's own 16px space, giving ~26-28px).
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll_rect = ui.available_rect_before_wrap();
        self.scroll_regions.push((scroll_rect, ScrollKind::Alarms));
        // All cards in this tab share the widest card's natural width.
        let mut card_w = 320.0f32;
        for id in &ids {
            if let Some(alarm) = self.data.alarms.iter().find(|a| &a.id == id) {
                let profile = profiles.get(&alarm.profile_id).cloned().unwrap_or_else(|| self.data.default_profile().clone());
                let gname = groups.get(&alarm.group_id).map(|g| g.name.clone()).unwrap_or_default();
                card_w = card_w.max(alarm_card_width(ui, self, alarm, &gname, &profile.name, profile.sound.is_missing(), single_line, now));
            }
        }
        let width_key = self.selected_group.clone().unwrap_or_default();
        if let Some(m) = self.card_widths.get(&width_key) {
            card_w = *m;
        }
        let card_w = card_w.min(scroll_rect.width()).max(200.0);
        let mut measured_card_w = 0.0f32;
        let scroll_out = ScrollArea::vertical()
            .auto_shrink(egui::Vec2b::new(false, false))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .vertical_scroll_offset(self.alarms_scroll_offset)
            .show(ui, |ui| {
            // Exact spacing: disable egui's automatic item spacing in this
            // list so add_space(16) means a true 16px (previously the auto
            // 10px stacked on top, giving 26px between cards).
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(LIST_MARGIN);
            for (idx, id) in ids.iter().enumerate() {
                let Some(alarm) = self.data.alarms.iter().find(|a| &a.id == id).cloned() else { continue };
                let profile = profiles.get(&alarm.profile_id).cloned().unwrap_or_else(|| self.data.default_profile().clone());
                let group_name = groups.get(&alarm.group_id).map(|g| g.name.clone()).unwrap_or_default();
                let missing = profile.sound.is_missing();
                let next_text = next_label(&alarm, self, now);
                let mut enabled_local = alarm.enabled;

                enum RowAction {
                    None,
                    Edit(Alarm),
                    Clone(Alarm),
                    Skip(String),
                    Delete(String),
                    EnabledChanged(bool),
                }
                let mut action = RowAction::None;

                // Drag from the card background (rect from last frame) onto
                // a group tab to move the alarm to that group. Widgets
                // inside the card (switch/buttons) still get their clicks.
                if let Some(rect) = self.card_rects.get(&alarm.id).copied() {
                    let dresp = ui.interact(rect, ui.make_persistent_id(("alarm_drag", alarm.id.clone())), Sense::drag());
                    if dresp.drag_started() {
                        self.dragging_alarm = Some(alarm.id.clone());
                    }
                    if dresp.dragged() {
                        if let Some(p) = dresp.interact_pointer_pos() {
                            self.drag_pointer = Some(p);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        }
                    }
                    if dresp.drag_stopped() {
                        if let Some(p) = self.drag_pointer {
                            if let Some((gid, _)) = self.group_pill_rects.iter().find(|(_, r)| r.contains(p)) {
                                let gid = gid.clone();
                                if alarm.group_id != gid {
                                    if let Some(stored) = self.data.alarms.iter_mut().find(|a| a.id == alarm.id) {
                                        stored.group_id = gid.clone();
                                    }
                                    self.wake_attempted_for = None;
                                    self.save_data();
                                    let gname = self.data.group_by_id(&gid).map(|g| g.name.clone()).unwrap_or_default();
                                    self.set_status(format!("Moved '{}' to {gname}", display_label(&alarm.label)));
                                }
                            }
                        }
                        self.dragging_alarm = None;
                        self.drag_pointer = None;
                    }
                }

                let frame_resp = egui::Frame::group(ui.style())
                    .fill(pal.card)
                    .stroke(egui::Stroke::new(1.0, pal.border))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(LIST_MARGIN, LIST_MARGIN);
                    ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        if switch(ui, &mut enabled_local, &pal) {
                            action = RowAction::EnabledChanged(enabled_local);
                        }
                        if single_line {
                            ui.add(egui::Label::new(RichText::new(format_time_of_day(alarm.hour, alarm.minute, use24)).strong()).selectable(false));
                            ui.add(
                                egui::Label::new(format!(
                                    "{} · {} · {} · {}",
                                    display_label(&alarm.label),
                                    alarm.schedule_text(use24, date_fmt),
                                    group_name,
                                    profile.name
                                ))
                                .wrap_mode(egui::TextWrapMode::Extend)
                                .selectable(false),
                            );
                            if missing {
                                let (wrect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                                paint_icon(ui.painter(), wrect.center(), 16.0, IconKind::Warn, pal.warning, pal.card);
                            }
                        } else {
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format_time_of_day(alarm.hour, alarm.minute, use24))
                                            .size(22.0)
                                            .strong()
                                            .color(if alarm.enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() }),
                                    )
                                    .selectable(false),
                                );
                            });
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(display_label(&alarm.label)).strong()).wrap().selectable(false));
                                ui.add(egui::Label::new(alarm.schedule_text(use24, date_fmt)).wrap().selectable(false));
                                ui.add(egui::Label::new(RichText::new(next_text.clone()).weak()).wrap().selectable(false));
                                ui.add(egui::Label::new(RichText::new(format!("{} · {}", group_name, profile.name)).size(T_SMALL).color(pal.muted)).selectable(false));
                                if missing {
                                    ui.horizontal(|ui| {
                                        let (wrect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                                        paint_icon(ui.painter(), wrect.center(), 16.0, IconKind::Warn, pal.warning, pal.card);
                                        ui.add(egui::Label::new(RichText::new(s::MISSING_SOUND).size(T_SMALL).color(pal.warning)).selectable(false));
                                    });
                                }
                            });
                        }
                    });
                    ui.horizontal(|ui| {
                        // Edit/Clone/Skip at the left; Delete (icon only) at the far right.
                        if painted_button(ui, Some(IconKind::Pencil), pal.accent, s::EDIT, BtnMode::Secondary, &pal) {
                            action = RowAction::Edit(alarm.clone());
                        }
                        if painted_button(ui, Some(IconKind::Copy), pal.violet, s::CLONE, BtnMode::Secondary, &pal) {
                            action = RowAction::Clone(alarm.clone());
                        }
                        if painted_button(ui, Some(IconKind::Skip), pal.warning, "Skip", BtnMode::Secondary, &pal) {
                            action = RowAction::Skip(alarm.id.clone());
                        }
                        if glyph_button(ui, IconKind::Trash, pal.danger, &pal, 38.0, "Delete") {
                            action = RowAction::Delete(alarm.id.clone());
                        }
                    });
                    });
                    // Measure the natural content width BEFORE set_width:
                    // set_width expands min_rect to the target, which made
                    // the measurement just echo the estimate back. Then
                    // stretch the frame to the uniform target width.
                    measured_card_w = measured_card_w.max(ui.min_rect().width() + LIST_MARGIN * 2.0);
                    ui.set_width((card_w - LIST_MARGIN * 2.0).max(120.0));
                });
                self.card_rects.insert(alarm.id.clone(), frame_resp.response.rect);

                match action {
                    RowAction::None => {}
                    RowAction::EnabledChanged(v) => {
                        if let Some(stored) = self.data.alarms.iter_mut().find(|a| &a.id == id) {
                            stored.enabled = v;
                        }
                        self.wake_attempted_for = None;
                        self.save_data();
                    }
                    RowAction::Edit(a) => {
                        self.draft = Some(AlarmDraft::from_alarm(self, &a));
                    }
                    RowAction::Clone(a) => {
                        let seq = self.data.next_seq;
                        self.data.next_seq += 1;
                        let mut c = a.clone();
                        c.id = new_id();
                        c.label = if c.label.trim().is_empty() { "Alarm (copy)".to_string() } else { format!("{} (copy)", c.label) };
                        c.seq = seq;
                        c.enabled = true;
                        c.skip_next = false;
                        c.last_fired_key = None;
                        self.data.alarms.push(c);
                        self.set_status("Alarm cloned");
                        self.save_data();
                    }
                    RowAction::Skip(target) => {
                        let new_val = match self.data.alarms.iter_mut().find(|a| a.id == target) {
                            Some(stored) => {
                                stored.skip_next = !stored.skip_next;
                                stored.skip_next
                            }
                            None => false,
                        };
                        self.set_status(if new_val { "Next occurrence will be skipped" } else { "Skip-next cleared" });
                        self.save_data();
                    }
                    RowAction::Delete(target) => {
                        let label = self
                            .data
                            .alarms
                            .iter()
                            .find(|a| a.id == target)
                            .map(|a| display_label(&a.label))
                            .unwrap_or_default();
                        self.data.alarms.retain(|a| a.id != target);
                        self.wake_attempted_for = None;
                        self.save_data();
                        self.set_status(format!("Deleted '{label}'"));
                    }
                }
                if idx + 1 < ids.len() {
                    ui.add_space(LIST_MARGIN);
                }
            }
        });

        draw_custom_scrollbar(
            ui,
            "alarms_scrollbar_area",
            scroll_rect,
            scroll_out.content_size.y,
            scroll_out.state.clamped_offset().y,
            &mut self.alarms_scroll_offset,
            &pal,
        );
        if measured_card_w > 0.0 && (measured_card_w - card_w).abs() > 2.0 {
            self.card_widths
                .insert(width_key, measured_card_w.min(scroll_rect.width()).max(200.0));
        }

        // Drag ghost following the pointer while moving an alarm between groups.
        if let (Some(drag_id), Some(p)) = (self.dragging_alarm.clone(), self.drag_pointer) {
            let ghost_text = self.data.alarms.iter().find(|a| a.id == drag_id).map(|a| {
                let target = self
                    .group_pill_rects
                    .iter()
                    .find(|(_, r)| r.contains(p))
                    .map(|(gid, _)| self.data.group_by_id(gid).map(|g| g.name.clone()).unwrap_or_default());
                format!(
                    "{} · {}{}",
                    format_time_of_day(a.hour, a.minute, use24),
                    display_label(&a.label),
                    target.as_ref().map(|n| format!(" → {n}")).unwrap_or_default()
                )
            });
            if let Some(text) = ghost_text {
                egui::Area::new(ui.make_persistent_id("alarm_drag_ghost"))
                    .fixed_pos(p + egui::vec2(14.0, 14.0))
                    .order(egui::Order::Foreground)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::group(ui.style())
                            .fill(pal.card)
                            .stroke(egui::Stroke::new(1.0, pal.accent))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.label(RichText::new(text).strong().color(pal.text));
                            });
                    });
            }
        }
    }

    pub fn render_alarm_editor(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.draft.take() else { return };
        let editing = draft.editing_id.is_some();
        let pal = self.palette();
        let groups = self.data.groups.clone();
        let profiles = self.data.profiles.clone();
        let use24 = self.uses_24();
        let now = now();
        let date_fmt = self.data.settings.date_format;
        let validation = draft.build_schedule(date_fmt);
        let series_preview: Vec<(u8, u8)> = if draft.series && !editing {
            series_times(
                draft.hour as u16 * 60 + draft.minute as u16,
                draft.series_end_hour as u16 * 60 + draft.series_end_minute as u16,
                draft.series_step as u16,
            )
        } else {
            Vec::new()
        };

        let mut save_clicked = false;
        let mut cancel_clicked = false;

        egui::Window::new(if editing { s::EDIT_ALARM } else { s::ADD_ALARM })
            .collapsible(false)
            .resizable(false)
            // Explicit initial size: auto-sizing on first open comes up
            // short for the Add dialog (its series section makes it
            // taller than Edit), stranding content behind the inner
            // scroll area's scrollbar.
            .default_size([552.0, 630.0])
            .order(egui::Order::Foreground)
            .frame(egui::Frame::window(&*ctx.global_style()).fill(pal.panel).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                    ui.set_width(520.0);
                    // --- time (Hour/Minute boxes only) ---
                    ui.horizontal(|ui| {
                        if use24 {
                            ui.label("Hour");
                            let mut h = draft.hour as i32;
                            if vertical_drag_value(ui, "alarm_hour", &mut h, 0, 23, &pal) {
                                draft.hour = h as u8;
                            }
                        } else {
                            let mut h12: i32 = if draft.hour == 0 { 12 } else if draft.hour > 12 { draft.hour as i32 - 12 } else { draft.hour as i32 };
                            ui.label("Hour");
                            if vertical_drag_value(ui, "alarm_hour12", &mut h12, 1, 12, &pal) {
                                let pm = draft.hour >= 12;
                                draft.hour = (if pm { if h12 == 12 { 12 } else { h12 + 12 } } else if h12 == 12 { 0 } else { h12 }) as u8;
                            }
                            let is_pm = draft.hour >= 12;
                            if ui.selectable_label(!is_pm, "AM").clicked() {
                                if draft.hour >= 12 {
                                    draft.hour -= 12;
                                }
                            }
                            if ui.selectable_label(is_pm, "PM").clicked() {
                                if draft.hour < 12 {
                                    draft.hour += 12;
                                }
                            }
                        }
                        ui.label(s::MINUTES);
                        let mut m = draft.minute as i32;
                        if vertical_drag_value(ui, "alarm_minute", &mut m, 0, 59, &pal) {
                            draft.minute = m as u8;
                        }
                    });
                    // --- schedule ---
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Repeat").strong());
                        ComboBox::from_id_salt("schedule_kind")
                            .selected_text(KIND_LABELS[draft.kind])
                            .show_ui(ui, |ui| {
                                for (i, label) in KIND_LABELS.iter().enumerate() {
                                    ui.selectable_value(&mut draft.kind, i, *label);
                                }
                            });
                    });
                    match draft.kind {
                        0 => {
                            ui.horizontal(|ui| {
                                ui.label(format!("Date ({}, empty = today/tomorrow)", date_fmt.label()));
                                date_input(ui, "alarm_date", &mut draft.date_text, date_fmt, now.date(), true);
                            });
                        }
                        2 => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(s::REPEAT_DAYS);
                                for (name, bit) in WEEKDAYS {
                                    let on = draft.mask & bit != 0;
                                    if ui.selectable_label(on, name).clicked() {
                                        draft.mask ^= bit;
                                    }
                                }
                            });
                        }
                        3 => {
                            ui.horizontal(|ui| {
                                ui.label(s::DAY_OF_MONTH);
                                let mut v = draft.month_day as i32;
                                if vertical_drag_value(ui, "month_day", &mut v, 1, 31, &pal) {
                                    draft.month_day = v as u8;
                                }
                            });
                        }
                        4 => {
                            ui.horizontal(|ui| {
                                ui.label(s::MONTH);
                                let mut v = draft.year_month as i32;
                                if vertical_drag_value(ui, "year_month", &mut v, 1, 12, &pal) {
                                    draft.year_month = v as u8;
                                }
                                ui.label(s::DAY);
                                let mut v = draft.year_day as i32;
                                if vertical_drag_value(ui, "year_day", &mut v, 1, 31, &pal) {
                                    draft.year_day = v as u8;
                                }
                            });
                        }
                        5 => {
                            ui.horizontal(|ui| {
                                ui.label(s::INTERVAL_MINUTES);
                                let mut v = draft.interval as i32;
                                if vertical_drag_value(ui, "interval_min", &mut v, 1, 1440, &pal) {
                                    draft.interval = v as u32;
                                }
                            });
                        }
                        6 => {
                            ui.horizontal(|ui| {
                                ui.label(s::INTERVAL_HOURS);
                                let mut v = draft.interval as i32;
                                if vertical_drag_value(ui, "interval_hr", &mut v, 1, 24, &pal) {
                                    draft.interval = v as u32;
                                }
                            });
                        }
                        _ => {}
                    }
                    // --- label / group / profile ---
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(s::LABEL).strong());
                        ui.add(TextEdit::singleline(&mut draft.label).desired_width(330.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label(s::GROUP);
                        let gname = groups.iter().find(|g| g.id == draft.group_id).map(|g| g.name.clone()).unwrap_or_default();
                        ComboBox::from_id_salt("draft_group").selected_text(gname).show_ui(ui, |ui| {
                            for g in &groups {
                                ui.selectable_value(&mut draft.group_id, g.id.clone(), &g.name);
                            }
                        });
                        ui.label(s::PROFILE);
                        let pname = profiles.iter().find(|p| p.id == draft.profile_id).map(|p| p.name.clone()).unwrap_or_default();
                        ComboBox::from_id_salt("draft_profile").selected_text(pname).show_ui(ui, |ui| {
                            for p in &profiles {
                                ui.selectable_value(&mut draft.profile_id, p.id.clone(), &p.name);
                            }
                        });
                    });
                    // --- series ---
                    if !editing {
                        ui.separator();
                        if ui.checkbox(&mut draft.series, s::CREATE_SERIES).changed() {}
                        if draft.series {
                            ui.horizontal(|ui| {
                                ui.label(s::SERIES_END);
                                let mut seh = draft.series_end_hour as i32;
                                if vertical_drag_value(ui, "series_end_hour", &mut seh, 0, 23, &pal) {
                                    draft.series_end_hour = seh as u8;
                                }
                                ui.label(":");
                                let mut sem = draft.series_end_minute as i32;
                                if vertical_drag_value(ui, "series_end_minute", &mut sem, 0, 59, &pal) {
                                    draft.series_end_minute = sem as u8;
                                }
                                ui.label(s::SERIES_STEP);
                                let mut v = draft.series_step as i32;
                                if vertical_drag_value(ui, "series_step", &mut v, 1, 720, &pal) {
                                    draft.series_step = v as u32;
                                }
                            });
                            if series_preview.is_empty() {
                                ui.label(RichText::new(s::SERIES_END_AFTER_START).color(egui::Color32::from_rgb(220, 80, 80)));
                            } else {
                                let times: Vec<String> = series_preview.iter().map(|(h, m)| format_time_of_day(*h, *m, use24)).collect();
                                ui.label(format!("{} alarm(s): {}", times.len(), times.join(", ")));
                            }
                        }
                    }
                    ui.separator();
                    // --- preview / validation ---
                    match &validation {
                        Err(e) => {
                            ui.label(RichText::new(e.clone()).color(egui::Color32::from_rgb(220, 80, 80)));
                        }
                        Ok(schedule) => {
                            let tmp = Alarm::new(draft.label.clone(), draft.hour, draft.minute, schedule.clone(), draft.group_id.clone(), draft.profile_id.clone(), 0);
                            match tmp.next_after(now) {
                                Some(nxt) => {
                                    ui.label(RichText::new(format!(
                                        "First ring: {} · {} ({})",
                                        format_datetime(nxt, use24, date_fmt),
                                        format_time_of_day(draft.hour, draft.minute, use24),
                                        format_until(now, nxt)
                                    )).weak());
                                }
                                None => {
                                    ui.label(RichText::new(s::NO_FUTURE_OCCURRENCE).color(egui::Color32::from_rgb(220, 80, 80)));
                                }
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        let can_save = validation.is_ok() && (!draft.series || editing || !series_preview.is_empty()) && !draft.group_id.is_empty() && !draft.profile_id.is_empty();
                        if painted_button_inner(ui, Some(IconKind::Save), pal.accent_text, if editing { s::SAVE } else { s::ADD }, BtnMode::Primary, &pal, 38.0, can_save) {
                            save_clicked = true;
                        }
                        if painted_button(ui, Some(IconKind::XIcon), pal.muted, s::CANCEL, BtnMode::Secondary, &pal) {
                            cancel_clicked = true;
                        }
                    });
                });
            });

        if cancel_clicked {
            return;
        }
        if save_clicked {
            if let Ok(schedule) = draft.build_schedule(date_fmt) {
                if let Some(id) = &draft.editing_id {
                    if let Some(stored) = self.data.alarms.iter_mut().find(|a| &a.id == id) {
                        stored.label = draft.label.clone();
                        stored.hour = draft.hour;
                        stored.minute = draft.minute;
                        stored.schedule = schedule;
                        stored.group_id = draft.group_id.clone();
                        stored.profile_id = draft.profile_id.clone();
                    }
                    self.set_status(s::ALARM_UPDATED);
                } else if draft.series {
                    let base_label = draft.label.trim().to_string();
                    let mut created = 0;
                    for (h, m) in &series_preview {
                        let seq = self.data.next_seq;
                        self.data.next_seq += 1;
                        let label = if series_preview.len() > 1 {
                            let t = format_time_of_day(*h, *m, self.uses_24());
                            if base_label.is_empty() { t } else { format!("{} {}", base_label, t) }
                        } else {
                            base_label.clone()
                        };
                        self.data.alarms.push(Alarm::new(label, *h, *m, schedule.clone(), draft.group_id.clone(), draft.profile_id.clone(), seq));
                        created += 1;
                    }
                    self.set_status(format!("Created {created} alarms"));
                } else {
                    let seq = self.data.next_seq;
                    self.data.next_seq += 1;
                    self.data.alarms.push(Alarm::new(draft.label.clone(), draft.hour, draft.minute, schedule, draft.group_id.clone(), draft.profile_id.clone(), seq));
                    self.set_status("Alarm created");
                }
                self.data.settings.last_group_id = Some(draft.group_id.clone());
                self.data.settings.last_profile_id = Some(draft.profile_id.clone());
                self.wake_attempted_for = None;
                self.save_data();
                return;
            }
        }
        self.draft = Some(draft);
    }

    pub fn render_profiles(&mut self, ui: &mut Ui) {
        let pal = self.palette();
        screen_title(ui, &pal, s::PROFILES);
        ui.label("A profile holds everything except time/date: sound, volume, snooze, wake-pc, popup… Pick one when creating an alarm.");
        ui.separator();
        // profile selector chips
        let profiles: Vec<Profile> = self.data.profiles.clone();
        ui.horizontal_wrapped(|ui| {
            for p in &profiles {
                let label = if p.sound.is_missing() { format!("{} (missing sound)", p.name) } else { p.name.clone() };
                let mode = if self.selected_profile.as_deref() == Some(p.id.as_str()) { BtnMode::Primary } else { BtnMode::Secondary };
                if painted_button_h(ui, None, pal.accent, &label, mode, &pal, 36.0) {
                    self.selected_profile = Some(p.id.clone());
                    self.profile_draft = Some(ProfileDraft::from_profile(p));
                }
            }
            if painted_button(ui, Some(IconKind::Plus), pal.success, s::NEW_PROFILE, BtnMode::Secondary, &pal) {
                self.selected_profile = None;
                self.profile_draft = Some(ProfileDraft::new_empty());
            }
        });

        if self.profile_draft.is_none() {
            if let Some(p) = profiles.first().cloned() {
                self.selected_profile = Some(p.id.clone());
                self.profile_draft = Some(ProfileDraft::from_profile(&p));
            }
        }
        let Some(mut draft) = self.profile_draft.take() else { return };
        let editing = draft.editing_id.is_some();

        ui.separator();
        section_label(ui, &pal, if editing { "Edit profile" } else { "New profile" });
        ui.horizontal(|ui| {
            ui.label(s::PROFILE_NAME);
            ui.add(TextEdit::singleline(&mut draft.name).desired_width(240.0));
        });
        ui.horizontal(|ui| {
            ui.label(s::SOUND_TYPE);
            ComboBox::from_id_salt("sound_kind")
                .selected_text(SOUND_LABELS[draft.kind])
                .show_ui(ui, |ui| {
                    for (i, label) in SOUND_LABELS.iter().enumerate() {
                        ui.selectable_value(&mut draft.kind, i, *label);
                    }
                });
        });
        match draft.kind {
            2 | 3 | 4 => {
                let hint = match draft.kind {
                    2 => "Path to sound file (mp3, wav, flac, ogg…)",
                    3 => "Folder — a random audio file from it plays",
                    _ => "Path to .m3u playlist",
                };
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut draft.path_text).hint_text(hint).desired_width(380.0));
                    if painted_button(ui, Some(IconKind::Search), pal.accent, "Browse…", BtnMode::Secondary, &pal) {
                        let picked = match draft.kind {
                            3 => rfd::FileDialog::new().pick_folder(),
                            4 => rfd::FileDialog::new().add_filter("Playlist", &["m3u", "m3u8"]).pick_file(),
                            _ => rfd::FileDialog::new()
                                .add_filter("Sound files", &["mp3", "wav", "flac", "ogg", "m4a", "aac", "wma"])
                                .pick_file(),
                        };
                        if let Some(p) = picked {
                            draft.path_text = p.to_string_lossy().to_string();
                        }
                    }
                });
            }
            5 => {
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut draft.path_text).hint_text("Program path").desired_width(300.0));
                    if painted_button(ui, Some(IconKind::Search), pal.accent, "Browse…", BtnMode::Secondary, &pal) {
                        if let Some(p) = rfd::FileDialog::new().pick_file() {
                            draft.path_text = p.to_string_lossy().to_string();
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Arguments");
                    ui.add(TextEdit::singleline(&mut draft.args_text).desired_width(300.0));
                });
            }
            6 => {
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut draft.path_text).hint_text("URL or file path").desired_width(380.0));
                });
            }
            _ => {}
        }
        ui.add(Slider::new(&mut draft.volume, 0..=100).text(s::VOLUME));
        ui.checkbox(&mut draft.force_system_volume, s::FORCE_VOLUME);
        ui.add_enabled(draft.force_system_volume, Slider::new(&mut draft.force_volume_percent, 0..=100).text(s::FORCE_VOLUME_TO));
        ui.checkbox(&mut draft.loop_sound, s::LOOP_SOUND);
        ui.horizontal(|ui| {
            ui.label(s::MAX_PLAY);
            let mut v = draft.max_play_minutes as i32;
            if vertical_drag_value(ui, "max_play_minutes", &mut v, 0, 600, &pal) {
                draft.max_play_minutes = v as u32;
            }
        });
        ui.horizontal(|ui| {
            ui.label(s::SNOOZE_MINUTES);
            let mut v = draft.snooze_minutes as i32;
            if vertical_drag_value(ui, "snooze_minutes", &mut v, 1, 240, &pal) {
                draft.snooze_minutes = v as u32;
            }
        });
        ui.checkbox(&mut draft.show_message, s::SHOW_MESSAGE);
        ui.checkbox(&mut draft.open_main_ui, s::OPEN_MAIN_UI);
        ui.checkbox(&mut draft.wake_computer, s::WAKE_COMPUTER);
        ui.checkbox(&mut draft.turn_monitor, s::TURN_MONITOR);
        ui.horizontal(|ui| {
            ui.checkbox(&mut draft.duck_others, s::DUCK_OTHERS);
            ui.add_enabled_ui(draft.duck_others, |ui| {
                ui.add(egui::Slider::new(&mut draft.duck_percent, 0..=100).suffix("%"));
            });
        });
        ui.label(RichText::new(s::FALLBACK_NOTE).weak().small());

        ui.horizontal(|ui| {
            // Test / stop preview
            let is_playing = self.audio_is_playing();
            let test_icon = if is_playing { IconKind::Stop } else { IconKind::Play };
            let test_label = if is_playing { s::STOP } else { s::TEST_PLAY };
            if painted_button(ui, Some(test_icon), if is_playing { pal.danger } else { pal.success }, test_label, BtnMode::Secondary, &pal) {
                if is_playing {
                    self.audio_stop();
                } else {
                    let temp = draft.to_profile(draft.editing_id.clone().unwrap_or_else(new_id));
                    self.start_alarm_test(temp);
                }
            }
            if editing && self.data.profiles.len() > 1 {
                if glyph_button(ui, IconKind::Trash, pal.danger, &pal, 38.0, "Delete") {
                    if let Some(id) = draft.editing_id.clone() {
                        self.confirm_delete_profile = Some(id);
                    }
                }
            }
        });
        // Autosave: apply any draft change to the stored profile
        // immediately (the Save button remains as an explicit
        // confirm, normally a no-op). New profiles get their id
        // assigned on first autosave so later frames update it.
        {
            let id = match &draft.editing_id {
                Some(id) => id.clone(),
                None => {
                    let id = new_id();
                    draft.editing_id = Some(id.clone());
                    id
                }
            };
            let applied = draft.to_profile(id.clone());
            let changed = match self.data.profiles.iter_mut().find(|p| p.id == id) {
                Some(stored) => {
                    let diff = *stored != applied;
                    if diff {
                        *stored = applied;
                    }
                    diff
                }
                None => {
                    self.data.profiles.push(applied);
                    true
                }
            };
            if changed {
                self.data.settings.last_profile_id = Some(id.clone());
                self.selected_profile = Some(id.clone());
                self.wake_attempted_for = None;
                self.save_data();
            }
        }
        self.profile_draft = Some(draft);
    }

    pub fn render_countdown(&mut self, ui: &mut Ui) {
        let pal = self.palette();
        screen_title(ui, &pal, s::COUNTDOWN);
        ui.horizontal(|ui| {
            let dur_mode = if self.countdown.mode == CountdownMode::Duration { BtnMode::Primary } else { BtnMode::Secondary };
            if painted_button_h(ui, None, pal.accent, "Duration", dur_mode, &pal, 36.0) && self.countdown.mode != CountdownMode::Duration {
                self.countdown.mode = CountdownMode::Duration;
                self.countdown.running = false;
                self.countdown.ends_at = None;
                self.countdown.last_tick_second = -1;
                self.countdown.remaining_secs = (self.countdown.h * 3600 + self.countdown.m * 60 + self.countdown.sec) as f64;
            }
            let tgt_mode = if self.countdown.mode == CountdownMode::Target { BtnMode::Primary } else { BtnMode::Secondary };
            if painted_button_h(ui, None, pal.accent, "Until date & time", tgt_mode, &pal, 36.0) && self.countdown.mode != CountdownMode::Target {
                self.countdown.mode = CountdownMode::Target;
                self.countdown.running = false;
                self.countdown.ends_at = None;
                self.countdown.last_tick_second = -1;
                self.countdown.remaining_secs = 0.0;
            }
        });
        // profile picker
        let profiles = self.data.profiles.clone();
        ui.horizontal(|ui| {
            ui.label(s::PROFILE);
            let cur = self
                .countdown
                .profile_id
                .as_ref()
                .and_then(|id| profiles.iter().find(|p| &p.id == id))
                .map(|p| p.name.clone())
                .unwrap_or_default();
            ComboBox::from_id_salt("countdown_profile").selected_text(cur).show_ui(ui, |ui| {
                for p in &profiles {
                    if let Some(pid) = &mut self.countdown.profile_id {
                        ui.selectable_value(pid, p.id.clone(), &p.name);
                    }
                }
            });
        });
        let running = self.countdown.running;
        match self.countdown.mode {
            CountdownMode::Duration => {
                ui.horizontal(|ui| {
                    ui.label(s::HOURS);
                    ui.add_enabled_ui(!running, |ui| {
                        let mut h = self.countdown.h as i32;
                        if vertical_drag_value(ui, "cd_h", &mut h, 0, 999, &pal) {
                            self.countdown.h = h as i64;
                        }
                    });
                    ui.label(s::MINUTES);
                    ui.add_enabled_ui(!running, |ui| {
                        let mut m = self.countdown.m as i32;
                        if vertical_drag_value(ui, "cd_m", &mut m, 0, 59, &pal) {
                            self.countdown.m = m as i64;
                        }
                    });
                    ui.label(s::SECONDS);
                    ui.add_enabled_ui(!running, |ui| {
                        let mut s = self.countdown.sec as i32;
                        if vertical_drag_value(ui, "cd_s", &mut s, 0, 59, &pal) {
                            self.countdown.sec = s as i64;
                        }
                    });
                });
                if !running && self.countdown.ends_at.is_none() {
                    self.countdown.remaining_secs = (self.countdown.h * 3600 + self.countdown.m * 60 + self.countdown.sec) as f64;
                }
            }
            CountdownMode::Target => {
                ui.horizontal(|ui| {
                    ui.label(format!("Date ({})", self.data.settings.date_format.label()));
                    let cd_fmt = self.data.settings.date_format;
                    date_input(ui, "cd_target_date", &mut self.countdown.target_date, cd_fmt, now().date(), !running);
                });
                ui.horizontal(|ui| {
                    ui.label(s::TIME);
                    ui.add_enabled_ui(!running, |ui| {
                        let (mut th, mut tm) = parse_time_input(&self.countdown.target_time).unwrap_or((23, 59));
                        if self.uses_24() {
                            ui.label("Hour");
                            let mut h = th as i32;
                            if vertical_drag_value(ui, "cd_target_hour", &mut h, 0, 23, &pal) {
                                th = h as u8;
                            }
                        } else {
                            let mut h12: i32 = if th == 0 { 12 } else if th > 12 { th as i32 - 12 } else { th as i32 };
                            ui.label("Hour");
                            if vertical_drag_value(ui, "cd_target_hour12", &mut h12, 1, 12, &pal) {
                                let pm = th >= 12;
                                th = (if pm { if h12 == 12 { 12 } else { h12 + 12 } } else if h12 == 12 { 0 } else { h12 }) as u8;
                            }
                        }
                        ui.label(s::MINUTES);
                        let mut m = tm as i32;
                        if vertical_drag_value(ui, "cd_target_minute", &mut m, 0, 59, &pal) {
                            tm = m as u8;
                        }
                        if !self.uses_24() {
                            let is_pm = th >= 12;
                            if ui.selectable_label(!is_pm, "AM").clicked() && th >= 12 {
                                th -= 12;
                            }
                            if ui.selectable_label(is_pm, "PM").clicked() && th < 12 {
                                th += 12;
                            }
                        }
                        self.countdown.target_time = format!("{:02}:{:02}", th, tm);
                    });
                });
                if !running {
                    // Live target (no Set button): edits apply immediately.
                    // Display stays 00:00:00 until activated.
                    match parse_target(&self.countdown.target_date, &self.countdown.target_time, self.data.settings.date_format) {
                        Ok(when) => {
                            self.countdown.ends_at = Some(when);
                            self.countdown.remaining_secs = 0.0;
                        }
                        Err(_) => {
                            self.countdown.ends_at = None;
                            self.countdown.remaining_secs = 0.0;
                        }
                    }
                }
                if let Some(ends) = self.countdown.ends_at {
                    ui.label(format!("Counting down to {}", format_datetime(ends, self.uses_24(), self.data.settings.date_format)));
                }
            }
        }
        ui.checkbox(&mut self.countdown.metronome, "Tick every second (metronome)");

        let remaining = self.countdown_remaining();
        ui.label(RichText::new(format_hms(remaining)).size(T_DISPLAY).strong().color(pal.text));
        let total = self.countdown.remaining_secs.max(1.0);
        let progress = if self.countdown.mode == CountdownMode::Duration && total > 1.0 {
            (1.0 - remaining / total).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        if progress > 0.0 {
            ui.add(egui::ProgressBar::new(progress));
        }

        ui.horizontal(|ui| {
            let (label, btn_mode) = match (self.countdown.mode, running) {
                (CountdownMode::Target, true) => (s::ACTIVATED, BtnMode::Amber),
                (CountdownMode::Target, false) => (s::ACTIVATE, BtnMode::Primary),
                (CountdownMode::Duration, true) => (s::PAUSE, BtnMode::Amber),
                (CountdownMode::Duration, false) => (s::START, BtnMode::Primary),
            };
            let start_icon = if running { IconKind::Pause } else { IconKind::Play };
            if painted_button(ui, Some(start_icon), pal.accent_text, label, btn_mode, &pal) {
                if running {
                    self.countdown.remaining_secs = remaining;
                    self.countdown.ends_at = None;
                    self.countdown.running = false;
                } else {
                    let secs = match self.countdown.mode {
                        CountdownMode::Duration => {
                            let t = self.countdown.h * 3600 + self.countdown.m * 60 + self.countdown.sec;
                            if t <= 0 { None } else { Some(t as f64) }
                        }
                        CountdownMode::Target => {
                            if let Some(ends) = self.countdown.ends_at {
                                Some(((ends - now()).num_seconds()).max(0) as f64)
                            } else {
                                match parse_target(&self.countdown.target_date, &self.countdown.target_time, self.data.settings.date_format) {
                                    Ok(when) => {
                                        self.countdown.ends_at = Some(when);
                                        Some(((when - now()).num_seconds()).max(0) as f64)
                                    }
                                    Err(e) => {
                                        self.set_status(e);
                                        None
                                    }
                                }
                            }
                        }
                    };
                    if let Some(t) = secs {
                        if t <= 0.0 {
                            self.set_status("Set a duration greater than zero");
                        } else {
                            self.countdown.remaining_secs = t;
                            self.countdown.ends_at = Some(now() + Duration::milliseconds((t * 1000.0) as i64));
                            self.countdown.running = true;
                            self.countdown.last_tick_second = -1;
                        }
                    }
                }
            }
            if painted_button(ui, Some(IconKind::Reset), pal.muted, s::RESET, BtnMode::Secondary, &pal) {
                self.countdown.running = false;
                self.countdown.ends_at = None;
                self.countdown.last_tick_second = -1;
                if self.countdown.mode == CountdownMode::Duration {
                    self.countdown.remaining_secs = (self.countdown.h * 3600 + self.countdown.m * 60 + self.countdown.sec) as f64;
                } else {
                    // Target mode reset: exactly 24h from now.
                    let t = now() + Duration::hours(24);
                    self.countdown.target_date = self.data.settings.date_format.format_date(t.date());
                    self.countdown.target_time = format!("{:02}:{:02}", t.hour(), t.minute());
                    self.countdown.remaining_secs = 0.0;
                }
            }
        });
    }

    pub fn render_stopwatch(&mut self, ui: &mut Ui) {
        let pal = self.palette();
        screen_title(ui, &pal, s::STOPWATCH);
        let elapsed = self.stopwatch.elapsed();
        let running = self.stopwatch.running();
        ui.label(RichText::new(format_stopwatch(elapsed)).size(T_DISPLAY).strong().color(pal.text));
        ui.horizontal(|ui| {
            let sw_label = if running { s::PAUSE } else if elapsed > 0.0 { s::RESUME } else { s::START };
            let sw_icon = if running { IconKind::Pause } else { IconKind::Play };
            if painted_button(ui, Some(sw_icon), pal.accent_text, sw_label, if running { BtnMode::Amber } else { BtnMode::Primary }, &pal) {
                if running {
                    self.stopwatch.accumulated_secs = elapsed;
                    self.stopwatch.started_at = None;
                } else {
                    self.stopwatch.started_at = Some(std::time::Instant::now());
                }
            }
            if running && painted_button(ui, Some(IconKind::Flag), pal.success, s::LAP, BtnMode::Secondary, &pal) {
                let e = self.stopwatch.elapsed();
                self.stopwatch.laps.push(format_stopwatch(e));
            }
            if elapsed > 0.0 || running {
                if painted_button(ui, Some(IconKind::Reset), pal.muted, s::RESET, BtnMode::Secondary, &pal) {
                    self.stopwatch.accumulated_secs = 0.0;
                    self.stopwatch.started_at = None;
                    self.stopwatch.laps.clear();
                }
            }
            if !self.stopwatch.laps.is_empty() {
                if painted_button(ui, Some(IconKind::Copy), pal.violet, s::COPY_LAPS, BtnMode::Secondary, &pal) {
                    ui.ctx().copy_text(self.stopwatch.laps.join("\n"));
                    self.set_status("Laps copied to clipboard");
                }
                if painted_button(ui, Some(IconKind::Save), pal.accent, "Save laps…", BtnMode::Secondary, &pal) {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Text files", &["txt"]).save_file() {
                        let _ = std::fs::write(&p, self.stopwatch.laps.join("\n"));
                        self.set_status(format!("Laps saved to {}", p.display()));
                    }
                }
            }
        });
        ui.separator();
        ScrollArea::vertical().show(ui, |ui| {
            for (i, lap) in self.stopwatch.laps.iter().enumerate() {
                ui.label(format!("Lap {}: {}", i + 1, lap));
            }
        });
    }

    pub fn render_about(&mut self, ui: &mut Ui) {
        let pal = self.palette();
        screen_title(ui, &pal, s::ABOUT);
        ui.add_space(4.0);
        egui::Frame::group(ui.style())
            .fill(pal.card)
            .stroke(egui::Stroke::new(1.0, pal.border))
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    let icon_size = ui.available_width().min(256.0);
                    if !self.app_icon_image(ui, icon_size) {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(icon_size, icon_size), Sense::click());
                        paint_icon(ui.painter(), rect.center(), icon_size - 32.0, IconKind::Clock, pal.warning, pal.card);
                    }
                    ui.label(RichText::new(s::APP_NAME).size(T_TITLE).strong().color(pal.text));
                    ui.label(RichText::new(s::APP_VERSION).size(T_BODY).color(pal.muted));
                });
                ui.add_space(12.0);
                ui.add(
                    egui::Label::new(
                        RichText::new("A lightweight, portable alarm clock for Windows — grouped alarms, wake-up series, reusable sound/volume profiles, and a tray icon that keeps working while the window is closed.")
                            .color(pal.text),
                    )
                    .wrap(),
                );
                let prev_y = ui.spacing().item_spacing.y;
                ui.spacing_mut().item_spacing.y = -2.0;
                let detail = |ui: &mut Ui, k: &str, v: &str| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(k).size(T_SMALL).color(pal.muted));
                        ui.label(RichText::new(v).size(T_SMALL).color(pal.text));
                    });
                };
                detail(ui, "Author:", s::AUTHOR);
                let build_date = NaiveDate::parse_from_str(s::BUILD_DATE, "%Y-%m-%d")
                    .map(|d| self.data.settings.date_format.format_date(d))
                    .unwrap_or_else(|_| s::BUILD_DATE.to_string());
                detail(ui, "Build date:", &build_date);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Homepage:").size(T_SMALL).color(pal.muted));
                    ui.hyperlink(s::HOMEPAGE_URL).context_menu(|ui| {
                        if ui.button(s::COPY_LINK).clicked() {
                            ui.ctx().copy_text(s::HOMEPAGE_URL.to_string());
                            ui.close();
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Report an issue:").size(T_SMALL).color(pal.muted));
                    ui.hyperlink(s::ISSUES_URL).context_menu(|ui| {
                        if ui.button(s::COPY_LINK).clicked() {
                            ui.ctx().copy_text(s::ISSUES_URL.to_string());
                            ui.close();
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Releases:").size(T_SMALL).color(pal.muted));
                    ui.hyperlink(s::RELEASES_URL).context_menu(|ui| {
                        if ui.button(s::COPY_LINK).clicked() {
                            ui.ctx().copy_text(s::RELEASES_URL.to_string());
                            ui.close();
                        }
                    });
                });
                detail(ui, "License:", s::LICENSE_NAME);
                ui.add(egui::Label::new(RichText::new(format!("Data file: {}", self.path.display())).size(T_SMALL).color(pal.muted)).wrap());
                ui.label(RichText::new("Portable: copy the exe and its data file anywhere — no installation needed.").size(T_SMALL).color(pal.muted));
                ui.label(RichText::new(s::BUILT_WITH).size(T_SMALL).color(pal.muted));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if painted_button(ui, Some(IconKind::Copy), pal.violet, s::COPY_DEBUG_INFO, BtnMode::Secondary, &pal) {
                        let enabled = self.data.alarms.iter().filter(|a| self.data.effectively_enabled(a)).count();
                        let info = format!(
                            "WakeTheRustApp {} (build {})\nOS: {} ({})\nData file: {}\nAlarms: {} ({} enabled)\nGroups: {}\nProfiles: {}",
                            s::APP_VERSION,
                            s::BUILD_DATE,
                            std::env::consts::OS,
                            std::env::consts::ARCH,
                            self.path.display(),
                            self.data.alarms.len(),
                            enabled,
                            self.data.groups.len(),
                            self.data.profiles.len()
                        );
                        ui.ctx().copy_text(info);
                        self.set_status(s::DEBUG_COPIED);
                    }
                    if painted_button(ui, Some(IconKind::Folder), pal.violet, s::OPEN_DATA_FOLDER, BtnMode::Secondary, &pal) {
                        if let Some(dir) = self.path.parent() {
                            if open::that(dir).is_err() {
                                self.set_status("Could not open data folder");
                            }
                        }
                    }
                });
                ui.spacing_mut().item_spacing.y = prev_y;
            });
    }

    pub fn render_settings(&mut self, ui: &mut Ui) {
        let pal = self.palette();
        screen_title(ui, &pal, s::SETTINGS);
        section_label(ui, &pal, s::TIME_FORMAT);
        ui.horizontal(|ui| {
            let use24 = self.uses_24();
            ui.label(format_time_of_day(19, 5, use24));
            // Dropdown restored. Workaround for egui's popup-size memory:
            // after a selection we bump the combo id generation, so the
            // next open gets a fresh popup area with no remembered
            // (clipped) height from the previous open.
            ComboBox::from_id_salt(format!("time_format_{}", self.time_combo_generation))
                .height(200.0)
                .selected_text(match self.data.settings.time_format {
                    TimeFormat::H24 => s::H24,
                    TimeFormat::H12 => s::H12,
                    TimeFormat::System => s::THEME_SYSTEM,
                })
                .show_ui(ui, |ui| {
                    if ui.selectable_value(&mut self.data.settings.time_format, TimeFormat::H24, s::H24).clicked()
                        || ui.selectable_value(&mut self.data.settings.time_format, TimeFormat::H12, s::H12).clicked()
                        || ui.selectable_value(&mut self.data.settings.time_format, TimeFormat::System, s::THEME_SYSTEM).clicked()
                    {
                        self.time_combo_generation += 1;
                        self.save_data();
                    }
                });
        });
        section_label(ui, &pal, s::DATE_FORMAT);
        ui.horizontal(|ui| {
            ui.label(self.data.settings.date_format.format_date(now().date()));
            let old_fmt = self.data.settings.date_format;
            let mut changed = false;
            ComboBox::from_id_salt("date_format")
                .selected_text(match self.data.settings.date_format {
                    DateFormat::Dmy => "dd/mm/yyyy",
                    DateFormat::Iso => "yyyy/mm/dd",
                    DateFormat::Mdy => "mm/dd/yyyy",
                })
                .show_ui(ui, |ui| {
                    changed |= ui.selectable_value(&mut self.data.settings.date_format, DateFormat::Dmy, "dd/mm/yyyy").clicked();
                    changed |= ui.selectable_value(&mut self.data.settings.date_format, DateFormat::Iso, "yyyy/mm/dd").clicked();
                    changed |= ui.selectable_value(&mut self.data.settings.date_format, DateFormat::Mdy, "mm/dd/yyyy").clicked();
                });
            if changed {
                if let Ok(Some(d)) = old_fmt.parse(&self.countdown.target_date.clone()) {
                    self.countdown.target_date = self.data.settings.date_format.format_date(d);
                }
                self.save_data();
            }
        });
        ui.separator();
        if ui.checkbox(&mut self.data.settings.run_at_startup, s::RUN_AT_STARTUP).changed() {
            let want = self.data.settings.run_at_startup;
            match crate::platform::set_autostart(want) {
                Ok(()) => {
                    self.set_status(if want { "Will run at Windows startup" } else { "Removed from startup" });
                    self.save_data();
                }
                Err(e) => {
                    self.data.settings.run_at_startup = crate::platform::autostart_enabled();
                    self.set_status(format!("Autostart failed: {e}"));
                }
            }
        }
        if ui.checkbox(&mut self.data.settings.always_on_top, s::ALWAYS_ON_TOP).changed() {
            let level = if self.data.settings.always_on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
            self.save_data();
        }
        ui.separator();
        section_label(ui, &pal, "Data");
        ui.horizontal(|ui| {
            if painted_button(ui, Some(IconKind::Save), pal.accent, s::BACKUP, BtnMode::Secondary, &pal) {
                self.backup_data();
            }
            if painted_button(ui, Some(IconKind::Folder), pal.violet, s::RESTORE, BtnMode::Secondary, &pal) {
                self.restore_data();
            }
        });
        ui.label(RichText::new(format!("Portable data file: {}", self.path.display())).weak().small());
        ui.label(RichText::new(s::HIDE_TO_TRAY_HINT).weak());
    }

    fn backup_data(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Alarm backup", &["json", "alm"])
            .set_file_name("alarm-backup.json")
            .save_file()
        {
            match serde_json::to_string_pretty(&self.data) {
                Ok(text) => match std::fs::write(&p, text) {
                    Ok(()) => self.set_status(format!("Backup saved to {}", p.display())),
                    Err(e) => self.set_status(format!("Backup failed: {e}")),
                },
                Err(e) => self.set_status(format!("Backup failed: {e}")),
            }
        }
    }

    fn restore_data(&mut self) {
        let Some(p) = rfd::FileDialog::new().add_filter("Alarm backup", &["json", "alm"]).pick_file() else { return };
        let Ok(text) = std::fs::read_to_string(&p) else {
            self.set_status("Restore failed: cannot read file");
            return;
        };
        // Whole-data backup?
        if let Ok(imported) = serde_json::from_str::<crate::model::Data>(&text) {
            if !imported.profiles.is_empty() {
                let settings = self.data.settings.clone();
                self.data.groups = imported.groups;
                self.data.profiles = imported.profiles;
                self.data.alarms = imported.alarms;
                self.data.settings = settings;
                self.data.next_seq = self.data.alarms.iter().map(|a| a.seq).max().unwrap_or(0) + 1;
                self.selected_group = None;
                self.selected_profile = self.data.profiles.first().map(|x| x.id.clone());
                self.profile_draft = None;
                self.save_data();
                self.set_status("Backup restored");
                return;
            }
        }
        // Bare alarm list?
        if let Ok(mut alarms) = serde_json::from_str::<Vec<Alarm>>(&text) {
            let first_group = self.data.groups.first().map(|g| g.id.clone()).unwrap_or_default();
            let first_profile = self.data.profiles.first().map(|p| p.id.clone()).unwrap_or_default();
            let mut seq = self.data.next_seq;
            for a in &mut alarms {
                if self.data.group_by_id(&a.group_id).is_none() {
                    a.group_id = first_group.clone();
                }
                if self.data.profile_by_id(&a.profile_id).is_none() {
                    a.profile_id = first_profile.clone();
                }
                a.seq = seq;
                seq += 1;
            }
            self.data.alarms = alarms;
            self.data.next_seq = seq;
            self.save_data();
            self.set_status("Alarms restored");
            return;
        }
        self.set_status("Restore failed: not a recognized backup file");
    }

    // ---------------- overlays: confirmations, missed, viewports ----------------

    pub fn render_confirmations(&mut self, ctx: &egui::Context) {
        let pal = self.palette();
        if let Some(gid) = self.confirm_delete_group.clone() {
            let mut del = false;
            let mut cancel = false;
            egui::Window::new(s::DELETE_GROUP_Q).collapsible(false).resizable(false).order(egui::Order::Foreground).frame(egui::Frame::window(&*ctx.global_style()).fill(pal.panel).inner_margin(egui::Margin::same(16))).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.label(s::DELETE_GROUP_Q);
                ui.horizontal(|ui| {
                    if painted_button(ui, Some(IconKind::Trash), pal.danger, s::DELETE_ALL, BtnMode::Danger, &pal) {
                        del = true;
                    }
                    if painted_button(ui, Some(IconKind::XIcon), pal.muted, s::CANCEL, BtnMode::Secondary, &pal) {
                        cancel = true;
                    }
                });
            });
            if del {
                self.data.groups.retain(|g| g.id != gid);
                self.data.alarms.retain(|a| a.group_id != gid);
                if self.renaming_group.as_deref() == Some(gid.as_str()) {
                    self.renaming_group = None;
                    self.rename_focus_pending = false;
                }
                self.selected_group = None;
                self.confirm_delete_group = None;
                self.wake_attempted_for = None;
                self.save_data();
                self.set_status("Group and its alarms deleted");
            } else if cancel {
                self.confirm_delete_group = None;
            }
        }
        if let Some(pid) = self.confirm_delete_profile.clone() {
            let mut del = false;
            let mut cancel = false;
            egui::Window::new(s::DELETE_PROFILE_Q).collapsible(false).resizable(false).order(egui::Order::Foreground).frame(egui::Frame::window(&*ctx.global_style()).fill(pal.panel).inner_margin(egui::Margin::same(16))).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.label(s::DELETE_PROFILE_Q);
                ui.horizontal(|ui| {
                    if glyph_button(ui, IconKind::Trash, pal.danger, &pal, 38.0, "Delete") {
                        del = true;
                    }
                    if painted_button(ui, Some(IconKind::XIcon), pal.muted, s::CANCEL, BtnMode::Secondary, &pal) {
                        cancel = true;
                    }
                });
            });
            if del {
                if let Some(first) = self.data.profiles.iter().find(|p| p.id != pid).map(|p| p.id.clone()) {
                    for a in self.data.alarms.iter_mut() {
                        if a.profile_id == pid {
                            a.profile_id = first.clone();
                        }
                    }
                    self.data.profiles.retain(|p| p.id != pid);
                    self.selected_profile = Some(first.clone());
                    if let Some(p) = self.data.profile_by_id(&first).cloned() {
                        self.profile_draft = Some(ProfileDraft::from_profile(&p));
                    }
                }
                self.confirm_delete_profile = None;
                self.wake_attempted_for = None;
                self.save_data();
            } else if cancel {
                self.confirm_delete_profile = None;
            }
        }
    }

    pub fn render_missed_window(&mut self, ctx: &egui::Context) {
        if self.missed.is_empty() {
            return;
        }
        let pal = self.palette();
        let items: Vec<MissedItem> = self.missed.clone();
        let use24 = self.uses_24();
        let profiles: HashMap<String, Profile> = self.data.profiles.iter().map(|p| (p.id.clone(), p.clone())).collect();
        let mut snooze_idx: Option<usize> = None;
        let mut dismiss_idx: Option<usize> = None;
        let mut dismiss_all = false;
        egui::Window::new("Missed alarms").collapsible(false).resizable(false).order(egui::Order::Foreground).frame(egui::Frame::window(&*ctx.global_style()).fill(pal.panel).inner_margin(egui::Margin::same(16))).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label("These alarms went off while the app was not running:");
            for (i, m) in items.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{} — {}", m.label, format_datetime(m.when, use24, self.data.settings.date_format)));
                    if let Some(p) = profiles.get(&m.profile_id) {
                        ui.label(RichText::new(format!("({}+{} min)", p.name, p.snooze_minutes)).weak());
                    }
                    if painted_button_h(ui, Some(IconKind::Clock), pal.accent, s::SNOOZE, BtnMode::Secondary, &pal, 34.0) {
                        snooze_idx = Some(i);
                    }
                    if painted_button_h(ui, Some(IconKind::XIcon), pal.danger, s::DISMISS, BtnMode::Danger, &pal, 34.0) {
                        dismiss_idx = Some(i);
                    }
                });
            }
            if painted_button(ui, Some(IconKind::Check), pal.success, "Dismiss all", BtnMode::Secondary, &pal) {
                dismiss_all = true;
            }
        });
        if let Some(i) = snooze_idx {
            if let Some(m) = self.missed.get(i).cloned() {
                let profile = self.data.profile_by_id(&m.profile_id).cloned().unwrap_or_else(|| self.data.default_profile().clone());
                crate::SharedState::lock(&self.shared.snoozes).push(crate::SnoozeEntry {
                    until: now() + Duration::minutes(profile.snooze_minutes.max(1) as i64),
                    items: vec![crate::RingItem { alarm_id: m.alarm_id.clone(), label: m.label.clone(), occurrence: m.when, profile }],
                });
                self.mark_missed_fired(&m);
                self.missed.remove(i);
                self.set_status("Snoozed");
            }
        }
        if let Some(i) = dismiss_idx {
            if let Some(m) = self.missed.get(i).cloned() {
                self.mark_missed_fired(&m);
                self.missed.remove(i);
            }
        }
        if dismiss_all {
            let all: Vec<MissedItem> = self.missed.clone();
            for m in &all {
                self.mark_missed_fired(m);
            }
            self.missed.clear();
            self.save_data();
        }
    }

    fn mark_missed_fired(&mut self, m: &MissedItem) {
        if let Some(a) = self.data.alarms.iter_mut().find(|a| a.id == m.alarm_id) {
            a.last_fired_key = Some(a.occurrence_key(m.when));
        }
    }

    pub fn render_alarm_viewport(&mut self, ctx: &egui::Context) {
        if !self.window_visible() {
            return; // never create a child viewport under a hidden parent
        }
        if self.shared.popup_subprocess_active.load(std::sync::atomic::Ordering::SeqCst) && !self.test_ringing {
            return; // the popup subprocess owns this alarm
        }
        let Some(ringing) = self.ringing.clone() else { return };
        let Some(first) = ringing.items.first().cloned() else { return };
        if !first.profile.show_message {
            return; // tray-only mode: flashing tray icon handles it
        }
        let pal = self.palette();
        let use24 = self.uses_24();
        let date_format = self.data.settings.date_format;
        let mut do_snooze = false;
        let mut do_dismiss = false;
        let painter = ctx.layer_painter(egui::LayerId::background());
        let popup_size = popup_window_size(&painter, &ringing, true);
        let mut popup_builder = egui::ViewportBuilder::default()
            .with_title(s::ALARMS)
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_inner_size(popup_size);
        // Center on the primary monitor once per alarm (position is
        // not re-applied afterwards, so dragging it around sticks).
        if self.popup_positioned_for != Some(ringing.started_at) {
            self.popup_positioned_for = Some(ringing.started_at);
            if let Some((cx, cy)) = crate::platform::primary_monitor_center(580.0, 340.0) {
                popup_builder = popup_builder.with_position(egui::Pos2::new(cx, cy));
            }
        }
        let focus_now = self.popup_focused_for != Some(ringing.started_at);
        if focus_now {
            self.popup_focused_for = Some(ringing.started_at);
        }
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("alarm_popup"),
            popup_builder,
            |ctx, _class| {
                if focus_now {
                    // Take focus once when the alarm activates.
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(egui::Margin::same(16)))
                    .show(ctx, |ui| {
                        let (snooze, dismiss) = alarm_popup_contents(ui, &ringing, &pal, use24, date_format);
                        do_snooze = snooze;
                        do_dismiss = dismiss;
                    });
            },
        );
        if do_snooze {
            self.snooze_ringing(ctx);
        } else if do_dismiss {
            self.dismiss_ringing(ctx);
        }
    }
}

/// Ideal alarm popup window size for the given ringing state: width
/// fits the button pair exactly (buttons + spacing + frame margins);
/// height is the summed content height with label wrapping estimated
/// from measured text widths at the content width.
pub fn popup_window_size(painter: &egui::Painter, ringing: &crate::Ringing, show_overdue: bool) -> egui::Vec2 {
    let content_w = 416.0f32;
    // top margin 16 + drag strip 14 + spacing 10 + datetime line (20px font)
    let mut h = 16.0 + 14.0 + 10.0 + 27.0;
    for item in &ringing.items {
        let (font_size, line_h) = if item.label.len() > 40 { (20.0, 27.0) } else { (30.0, 40.0) };
        let galley = painter.layout_no_wrap(item.label.clone(), egui::FontId::proportional(font_size), egui::Color32::WHITE);
        let lines = (galley.size().x / content_w).ceil().max(1.0);
        h += 10.0 + line_h * lines;
    }
    if show_overdue {
        h += 10.0 + 17.0;
    }
    h += 10.0 + 17.0; // profile line
    h += 16.0 + 56.0 + 16.0; // add_space + buttons + bottom margin
    egui::vec2(448.0, (h + 2.0).clamp(210.0, 760.0))
}

/// Alarm popup contents shared by the in-app child viewport (main
/// window visible / open_main_ui) and the separate `--popup` process
/// used while the main window is hidden in the tray. Returns
/// (snooze_clicked, dismiss_clicked).
pub fn alarm_popup_contents(
    ui: &mut Ui,
    ringing: &crate::Ringing,
    pal: &Palette,
    use24: bool,
    date_format: DateFormat,
) -> (bool, bool) {
    let Some(first) = ringing.items.first() else {
        return (false, false);
    };
    let overdue_secs = (now() - ringing.started_at).num_seconds();
    let mut do_snooze = false;
    let mut do_dismiss = false;
    // Drag handle (frameless popup windows): invisible strip at top.
    let (_, drag_resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 14.0), egui::Sense::drag());
    if drag_resp.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    ui.vertical_centered(|ui| {
        ui.add(egui::Label::new(RichText::new(format_datetime(first.occurrence, use24, date_format)).size(20.0).color(pal.muted)).selectable(false));
        for item in &ringing.items {
            let size = if item.label.len() > 40 { 20.0 } else { 30.0 };
            ui.add(egui::Label::new(RichText::new(&item.label).size(size).strong().color(pal.text)).selectable(false));
        }
        if overdue_secs > 5 {
            ui.add(egui::Label::new(RichText::new(format!("({} {}s)", s::ALARM_TIME_IS, overdue_secs)).color(pal.muted)).selectable(false));
        }
        ui.add(egui::Label::new(RichText::new(format!("Profile: {}", first.profile.name)).color(pal.muted)).selectable(false));
    });
    ui.add_space(16.0);
    // Pointer-only buttons, equal size, centered as a pair: Snooze
    // primary left, Dismiss (red) right. Keyboard activation is
    // deliberately impossible (sleepy-mistake-proof).
    ui.horizontal(|ui| {
        // Equal buttons filling the content width exactly (accounting
        // for egui's automatic item spacing between widgets), so the
        // left/right frame margins end up identical.
        let sp = ui.spacing().item_spacing.x;
        let btn_w = ((ui.available_width() - 16.0 - 2.0 * sp) / 2.0).max(120.0);
        if big_button(ui, Some(IconKind::Clock), pal.accent_text, &format!("{} +{} min", s::SNOOZE, first.profile.snooze_minutes), true, false, pal, egui::vec2(btn_w, 56.0)) {
            do_snooze = true;
        }
        ui.add_space(25.0);
        if big_button(ui, Some(IconKind::XIcon), pal.danger, s::DISMISS, false, true, pal, egui::vec2(btn_w, 56.0)) {
            do_dismiss = true;
        }
    });
    (do_snooze, do_dismiss)
}

fn parse_target(date: &str, time: &str, fmt: DateFormat) -> Result<NaiveDateTime, String> {
    let d = fmt
        .parse(date.trim())?
        .ok_or_else(|| format!("Invalid date '{date}' — use {}", fmt.label()))?;
    let (h, m) = parse_time_input(time).ok_or_else(|| format!("Invalid time '{time}'"))?;
    let t = chrono::NaiveTime::from_hms_opt(h as u32, m as u32, 0).ok_or("Invalid time")?;
    Ok(d.and_time(t))
}
