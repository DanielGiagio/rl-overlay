use std::cell::Cell;
use std::time::{Duration, Instant};

use eframe::egui;
use rl_core::HudCorner;

use crate::theme;

#[derive(Debug, Clone)]
pub struct ToastMessage {
    pub title: String,
    pub detail: String,
    pub accent: egui::Color32,
    pub expires_at: Instant,
}

#[derive(Debug, Clone)]
pub enum BadgeState {
    Offline,
    Armed {
        queued_count: usize,
    },
    Recording {
        mode_label: String,
        score: (i32, i32),
    },
    IgnoredSession {
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct SessionHudData {
    pub wins: u32,
    pub losses: u32,
    pub playlist_label: Option<String>,
    pub current_mmr: Option<f64>,
    pub delta_mmr: f64,
    pub show_at_zero: bool,
    pub is_mock: bool,
}

pub struct WidgetContext<'a> {
    pub target_label: &'a str,
    pub hotkey_label: &'a str,
    pub hud_corner: HudCorner,
    pub hud_opacity_pct: u8,
    pub hud_scale_pct: u8,
    pub hud_stack_offset: Cell<f32>,
    pub badge_state: &'a BadgeState,
    pub session_hud: Option<&'a SessionHudData>,
    pub active_toast: Option<&'a ToastMessage>,
}

pub trait OverlayWidget {
    fn id(&self) -> &'static str;
    fn enabled(&self) -> bool;
    fn set_enabled(&mut self, enabled: bool);
    fn draw(&mut self, ctx: &egui::Context, state: &WidgetContext<'_>);
}

const HUD_MARGIN: f32 = 20.0;
const HUD_STACK_GAP: f32 = 10.0;

fn hud_scale(pct: u8) -> f32 {
    f32::from(pct.clamp(70, 150)) / 100.0
}

fn hud_anchor(corner: HudCorner, stack_offset: f32) -> (egui::Align2, [f32; 2]) {
    match corner {
        HudCorner::TopLeft => (
            egui::Align2::LEFT_TOP,
            [HUD_MARGIN, HUD_MARGIN + stack_offset],
        ),
        HudCorner::TopRight => (
            egui::Align2::RIGHT_TOP,
            [-HUD_MARGIN, HUD_MARGIN + stack_offset],
        ),
        HudCorner::BottomLeft => (
            egui::Align2::LEFT_BOTTOM,
            [HUD_MARGIN, -(HUD_MARGIN + stack_offset)],
        ),
        HudCorner::BottomRight => (
            egui::Align2::RIGHT_BOTTOM,
            [-HUD_MARGIN, -(HUD_MARGIN + stack_offset)],
        ),
    }
}

fn toast_anchor(hud_corner: HudCorner) -> (egui::Align2, [f32; 2]) {
    match hud_corner {
        HudCorner::TopRight | HudCorner::BottomRight => (egui::Align2::LEFT_TOP, [20.0, 20.0]),
        HudCorner::TopLeft | HudCorner::BottomLeft => (egui::Align2::RIGHT_TOP, [-20.0, 20.0]),
    }
}

pub struct StatusBadgeWidget {
    pub enabled: bool,
}

impl Default for StatusBadgeWidget {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl OverlayWidget for StatusBadgeWidget {
    fn id(&self) -> &'static str {
        "Auto-Replay Status Badge"
    }

    fn enabled(&self) -> bool {
        self.enabled
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn draw(&mut self, ctx: &egui::Context, state: &WidgetContext<'_>) {
        let hk = state.hotkey_label;
        let s = hud_scale(state.hud_scale_pct);
        let (dot_color, border_accent, title, subtitle) = match state.badge_state {
            BadgeState::Recording { mode_label, score } => (
                theme::EMERALD,
                theme::EMERALD,
                format!("{}  •  TRACKING", mode_label.to_uppercase()),
                format!("Score {}-{}  •  {hk} for menu", score.0, score.1),
            ),
            BadgeState::IgnoredSession { reason } => (
                theme::TEXT_MUTED,
                theme::BORDER_SUBTLE,
                "AUTO-REPLAY PAUSED".to_string(),
                format!("{reason}  •  {hk} for menu"),
            ),
            BadgeState::Armed { queued_count } => {
                let sub = if *queued_count > 0 {
                    format!("{queued_count} queued  •  {hk} for menu")
                } else {
                    format!("Waiting for match  •  {hk} for menu")
                };
                (theme::SKY, theme::SKY, "AUTO-REPLAY ARMED".to_string(), sub)
            }
            BadgeState::Offline => (
                theme::AMBER,
                theme::BORDER_SUBTLE,
                "STATS API OFFLINE".to_string(),
                format!("{}  •  Press {hk} to configure", state.target_label),
            ),
        };

        let stack_offset = state.hud_stack_offset.get();
        let (align, offset) = hud_anchor(state.hud_corner, stack_offset);
        let pad_x = (14.0 * s).round() as i8;
        let pad_y = (9.0 * s).round() as i8;
        let radius = (10.0 * s).round().clamp(4.0, 18.0) as u8;
        let area_resp = egui::Area::new(egui::Id::unique("status_badge_widget"))
            .anchor(align, offset)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::hud_surface(state.hud_opacity_pct))
                    .corner_radius(egui::CornerRadius::same(radius))
                    .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                    .stroke(egui::Stroke::new(
                        1.0,
                        theme::hud_border(border_accent, state.hud_opacity_pct),
                    ))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0 * s;
                        ui.horizontal(|ui| {
                            let dot_d = 8.0 * s;
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(dot_d, dot_d),
                                egui::Sense::hover(),
                            );
                            ui.painter()
                                .circle_filled(rect.center(), dot_d * 0.5, dot_color);
                            ui.add_space(4.0 * s);
                            ui.label(
                                egui::RichText::new(title)
                                    .size(12.5 * s)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            );
                        });
                        ui.label(
                            egui::RichText::new(subtitle)
                                .size(11.0 * s)
                                .color(theme::TEXT_SECONDARY),
                        );
                    });
            });
        state
            .hud_stack_offset
            .set(stack_offset + area_resp.response.rect.height() + HUD_STACK_GAP * s);
    }
}

pub struct ToastWidget {
    pub enabled: bool,
}

impl Default for ToastWidget {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl OverlayWidget for ToastWidget {
    fn id(&self) -> &'static str {
        "Replay Save Toasts"
    }

    fn enabled(&self) -> bool {
        self.enabled
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn draw(&mut self, ctx: &egui::Context, state: &WidgetContext<'_>) {
        let Some(toast) = state.active_toast else {
            return;
        };

        let now = Instant::now();
        if now >= toast.expires_at {
            return;
        }

        let remaining = toast.expires_at.saturating_duration_since(now);
        ctx.request_repaint_after(remaining + Duration::from_millis(20));

        let s = hud_scale(state.hud_scale_pct);
        let pad_x = (16.0 * s).round() as i8;
        let pad_y = (11.0 * s).round() as i8;
        let radius = (10.0 * s).round().clamp(4.0, 18.0) as u8;
        let (align, offset) = toast_anchor(state.hud_corner);
        egui::Area::new(egui::Id::unique("toast_widget"))
            .anchor(align, offset)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::hud_surface(state.hud_opacity_pct.max(85)))
                    .corner_radius(egui::CornerRadius::same(radius))
                    .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                    .stroke(egui::Stroke::new(1.2, toast.accent))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0 * s;
                        ui.label(
                            egui::RichText::new(&toast.title)
                                .size(12.5 * s)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(&toast.detail)
                                .size(11.5 * s)
                                .color(theme::TEXT_SECONDARY),
                        );
                    });
            });
    }
}

pub struct SessionHudWidget {
    pub enabled: bool,
}

impl Default for SessionHudWidget {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl OverlayWidget for SessionHudWidget {
    fn id(&self) -> &'static str {
        "Session W/L & MMR HUD"
    }

    fn enabled(&self) -> bool {
        self.enabled
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn draw(&mut self, ctx: &egui::Context, state: &WidgetContext<'_>) {
        let Some(data) = state.session_hud else {
            return;
        };

        let total = data.wins + data.losses;
        if total == 0 && !data.show_at_zero && !data.is_mock {
            return;
        }

        let s = hud_scale(state.hud_scale_pct);
        let delta_rounded = data.delta_mmr.round() as i32;
        let (delta_text, delta_color) = if delta_rounded > 0 {
            (format!("+{delta_rounded}"), theme::EMERALD)
        } else if delta_rounded < 0 {
            (format!("{delta_rounded}"), theme::CORAL)
        } else {
            ("±0".to_string(), theme::TEXT_SECONDARY)
        };

        let stack_offset = state.hud_stack_offset.get();
        let (align, offset) = hud_anchor(state.hud_corner, stack_offset);
        let pad_x = (14.0 * s).round() as i8;
        let pad_y = (9.0 * s).round() as i8;
        let radius = (10.0 * s).round().clamp(4.0, 18.0) as u8;
        let area_resp = egui::Area::new(egui::Id::unique("session_hud_widget"))
            .anchor(align, offset)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::hud_surface(state.hud_opacity_pct))
                    .corner_radius(egui::CornerRadius::same(radius))
                    .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                    .stroke(egui::Stroke::new(
                        1.0,
                        theme::hud_border(theme::BORDER_SUBTLE, state.hud_opacity_pct),
                    ))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0 * s;
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("SESSION")
                                    .size(11.0 * s)
                                    .strong()
                                    .color(theme::TEXT_SECONDARY),
                            );
                            ui.label(
                                egui::RichText::new(format!("{}W", data.wins))
                                    .size(12.5 * s)
                                    .strong()
                                    .color(theme::EMERALD),
                            );
                            ui.label(
                                egui::RichText::new("-")
                                    .size(12.0 * s)
                                    .color(theme::TEXT_MUTED),
                            );
                            ui.label(
                                egui::RichText::new(format!("{}L", data.losses))
                                    .size(12.5 * s)
                                    .strong()
                                    .color(theme::CORAL),
                            );
                        });

                        if let Some(playlist) = &data.playlist_label {
                            ui.horizontal(|ui| {
                                let mmr_part = data
                                    .current_mmr
                                    .map(|m| format!("{playlist}: {}", m.round() as i32))
                                    .unwrap_or_else(|| playlist.clone());
                                ui.label(
                                    egui::RichText::new(mmr_part)
                                        .size(11.0 * s)
                                        .color(theme::TEXT_PRIMARY),
                                );
                                if data.current_mmr.is_some() {
                                    ui.label(
                                        egui::RichText::new(format!("({delta_text})"))
                                            .size(11.0 * s)
                                            .strong()
                                            .color(delta_color),
                                    );
                                }
                            });
                        } else {
                            ui.label(
                                egui::RichText::new("Waiting for tracked match")
                                    .size(10.5 * s)
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                    });
            });
        state
            .hud_stack_offset
            .set(stack_offset + area_resp.response.rect.height() + HUD_STACK_GAP * s);
    }
}
