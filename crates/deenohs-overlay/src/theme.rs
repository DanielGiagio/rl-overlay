use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};

// Midnight Slate & Electric Sky Blue palette
pub const BG_SHELL: Color32 = Color32::from_rgba_unmultiplied_const(16, 21, 31, 246);
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(12, 17, 26);
pub const BG_CARD: Color32 = Color32::from_rgb(23, 30, 44);
pub const BG_INPUT: Color32 = Color32::from_rgb(13, 18, 28);
pub const BG_HOVER: Color32 = Color32::from_rgb(31, 41, 59);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 50, 72);
pub const BORDER_SHELL: Color32 = Color32::from_rgba_unmultiplied_const(56, 189, 248, 95);

pub const SKY: Color32 = Color32::from_rgb(56, 189, 248);
pub const SKY_SOFT: Color32 = Color32::from_rgba_unmultiplied_const(56, 189, 248, 34);
pub const EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
pub const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const CORAL: Color32 = Color32::from_rgb(248, 113, 113);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 163, 184);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(100, 116, 139);
pub const TEXT_ON_SKY: Color32 = Color32::from_rgb(9, 14, 24);

pub fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size.y = 28.0;

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_SHELL;
    visuals.panel_fill = BG_SHELL;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.window_stroke = Stroke::new(1.0, BORDER_SHELL);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.override_text_color = Some(TEXT_PRIMARY);

    visuals.selection.bg_fill = SKY_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, SKY);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(28, 37, 54);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(28, 37, 54);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, SKY);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = Color32::from_rgb(38, 52, 74);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(38, 52, 74);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2, SKY);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    style.visuals = visuals;
    ctx.set_global_style(style);
}

pub fn hud_surface(opacity_pct: u8) -> Color32 {
    let clamped = opacity_pct.clamp(50, 100);
    let alpha = ((clamped as f32 / 100.0) * 245.0).round() as u8;
    Color32::from_rgba_unmultiplied(16, 21, 31, alpha)
}

pub fn hud_border(accent: Color32, opacity_pct: u8) -> Color32 {
    let clamped = opacity_pct.clamp(50, 100);
    let alpha = ((clamped as f32 / 100.0) * 145.0).round() as u8;
    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), alpha)
}

pub fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(BG_CARD)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                add_contents(ui);
            });
        });
}

pub fn accent_card(ui: &mut egui::Ui, accent: Color32, add_contents: impl FnOnce(&mut egui::Ui)) {
    let fill = Color32::from_rgba_unmultiplied(20, 30, 46, 255);
    let border = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 135);
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .stroke(Stroke::new(1.0, border))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                add_contents(ui);
            });
        });
}

pub fn section_heading(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(13.5).strong().color(TEXT_PRIMARY));
}

pub fn muted_caption(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(11.5).color(TEXT_SECONDARY));
}

pub fn primary_button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).strong().size(12.5).color(TEXT_ON_SKY))
        .fill(if enabled {
            SKY
        } else {
            Color32::from_rgb(56, 86, 108)
        })
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8));
    ui.add_enabled(enabled, btn)
}

pub fn pill_toggle(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let (fill, border, text_color) = if selected {
        (SKY_SOFT, Stroke::new(1.0, SKY), SKY)
    } else {
        (
            Color32::from_rgb(28, 37, 54),
            Stroke::new(1.0, BORDER_SUBTLE),
            TEXT_SECONDARY,
        )
    };
    let btn = egui::Button::new(RichText::new(label).size(12.0).color(text_color))
        .fill(fill)
        .stroke(border)
        .corner_radius(CornerRadius::same(8));
    ui.add(btn)
}

pub fn status_chip(ui: &mut egui::Ui, color: Color32, text: &str) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28);
    let border = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110);
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(9, 3))
        .stroke(Stroke::new(1.0, border))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(color));
        });
}
