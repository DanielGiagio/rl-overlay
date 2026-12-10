use std::time::{Duration, Instant};

use eframe::egui;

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
        let (dot_color, title, subtitle) = match state.badge_state {
            BadgeState::Recording { mode_label, score } => (
                egui::Color32::from_rgb(65, 210, 115),
                format!("{}  •  TRACKING", mode_label.to_uppercase()),
                format!("Score {}-{}  •  {hk} for menu", score.0, score.1),
            ),
            BadgeState::IgnoredSession { reason } => (
                egui::Color32::from_rgb(150, 150, 165),
                "AUTO-REPLAY PAUSED".to_string(),
                format!("{reason}  •  {hk} for menu"),
            ),
            BadgeState::Armed { queued_count } => {
                let sub = if *queued_count > 0 {
                    format!("{queued_count} queued  •  {hk} for menu")
                } else {
                    format!("Waiting for match  •  {hk} for menu")
                };
                (
                    egui::Color32::from_rgb(225, 55, 55),
                    "AUTO-REPLAY ARMED".to_string(),
                    sub,
                )
            }
            BadgeState::Offline => (
                egui::Color32::from_rgb(130, 130, 145),
                "STATS API OFFLINE".to_string(),
                format!("{}  •  Press {hk} to configure", state.target_label),
            ),
        };

        egui::Area::new(egui::Id::unique("status_badge_widget"))
            .anchor(egui::Align2::LEFT_TOP, [20.0, 20.0])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_rgba_unmultiplied(15, 15, 19, 220))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .stroke(egui::Stroke::new(
                        1.0,
                        egui::Color32::from_rgba_unmultiplied(225, 55, 55, 180),
                    ))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 4.0, dot_color);
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(title)
                                    .size(13.0)
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            );
                        });
                        ui.label(
                            egui::RichText::new(subtitle)
                                .size(11.0)
                                .color(egui::Color32::from_rgb(170, 170, 182)),
                        );
                    });
            });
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

        egui::Area::new(egui::Id::unique("toast_widget"))
            .anchor(egui::Align2::RIGHT_TOP, [-20.0, 20.0])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_rgba_unmultiplied(15, 15, 19, 235))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .stroke(egui::Stroke::new(1.2, toast.accent))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(&toast.title)
                                .size(13.0)
                                .strong()
                                .color(egui::Color32::WHITE),
                        );
                        ui.label(
                            egui::RichText::new(&toast.detail)
                                .size(11.5)
                                .color(egui::Color32::from_rgb(185, 185, 195)),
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

        let delta_rounded = data.delta_mmr.round() as i32;
        let (delta_text, delta_color) = if delta_rounded > 0 {
            (
                format!("+{delta_rounded}"),
                egui::Color32::from_rgb(65, 210, 115),
            )
        } else if delta_rounded < 0 {
            (
                format!("{delta_rounded}"),
                egui::Color32::from_rgb(235, 95, 95),
            )
        } else {
            ("±0".to_string(), egui::Color32::from_rgb(165, 165, 180))
        };

        egui::Area::new(egui::Id::unique("session_hud_widget"))
            .anchor(egui::Align2::LEFT_TOP, [20.0, 82.0])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_rgba_unmultiplied(15, 15, 19, 220))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .stroke(egui::Stroke::new(
                        1.0,
                        egui::Color32::from_rgba_unmultiplied(120, 120, 140, 140),
                    ))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("SESSION")
                                    .size(11.0)
                                    .strong()
                                    .color(egui::Color32::from_rgb(175, 175, 190)),
                            );
                            ui.label(
                                egui::RichText::new(format!("{}W", data.wins))
                                    .size(12.5)
                                    .strong()
                                    .color(egui::Color32::from_rgb(65, 210, 115)),
                            );
                            ui.label(
                                egui::RichText::new("-")
                                    .size(12.0)
                                    .color(egui::Color32::from_rgb(150, 150, 165)),
                            );
                            ui.label(
                                egui::RichText::new(format!("{}L", data.losses))
                                    .size(12.5)
                                    .strong()
                                    .color(egui::Color32::from_rgb(235, 95, 95)),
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
                                        .size(11.0)
                                        .color(egui::Color32::from_rgb(210, 210, 220)),
                                );
                                ui.label(
                                    egui::RichText::new(format!("({delta_text})"))
                                        .size(11.0)
                                        .strong()
                                        .color(delta_color),
                                );
                            });
                        } else {
                            ui.label(
                                egui::RichText::new("Waiting for ranked match")
                                    .size(10.5)
                                    .color(egui::Color32::from_rgb(150, 150, 165)),
                            );
                        }
                    });
            });
    }
}
