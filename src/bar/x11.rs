//! X11 shares one immutable output layout per session. Re-query only on
//! startup or explicit refresh, never on every UI frame.
use super::*;
use crate::backend::x11::{Layout as DisplayLayout, Output};

pub(super) fn selector(
    ui: &mut egui::Ui,
    id: &str,
    outputs: &[Output],
    target: &mut Monitors,
) -> bool {
    let before = target.clone();
    let label = match target {
        Monitors::All => format!("All displays ({})", outputs.len()),
        Monitors::Primary | Monitors::Focused => "Primary".to_owned(),
        Monitors::Select(name) => outputs
            .iter()
            .find(|o| o.name == *name)
            .map(Output::label)
            .unwrap_or_else(|| name.clone()),
    };
    egui::ComboBox::from_id_salt(id)
        .width(256.)
        .height(180.)
        .truncate()
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.selectable_value(target, Monitors::Primary, "Primary");
            for output in outputs {
                ui.selectable_value(
                    target,
                    Monitors::Select(output.name.clone()),
                    output.label(),
                );
            }
            ui.selectable_value(
                target,
                Monitors::All,
                format!("All displays ({})", outputs.len()),
            );
        });
    *target != before
}

impl BarApp {
    pub(super) fn display_row(&mut self, ui: &mut egui::Ui) {
        let running = self.state.is_active();
        let p = self.palette;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Display").size(12.).color(p.muted));
            ui.add_enabled_ui(!running, |ui| {
                if selector(
                    ui,
                    "x11_session_target",
                    &self.state.outputs,
                    &mut self.state.monitors,
                ) {
                    self.dispatch(BarAction::UpdatePrefs {
                        system_audio: self.state.system_audio,
                        overlay: self.state.overlay,
                        hyprland_bindings: self.state.hyprland_bindings,
                        monitors: self.state.monitors.clone(),
                    });
                }
                if button(
                    ui,
                    "Refresh",
                    p.secondary_tint(),
                    Lead::None,
                    true,
                    ButtonSpec::CHIP,
                )
                .clicked()
                {
                    self.state.refresh_x11();
                }
            });
            match DisplayLayout::resolve(&self.state.outputs, &self.state.monitors) {
                Ok(layout) => {
                    ui.label(
                        RichText::new(format!(
                            "{} × {} video",
                            layout.screen.width, layout.screen.height
                        ))
                        .size(12.)
                        .color(p.muted),
                    );
                }
                Err(err) => {
                    ui.label(RichText::new("Unavailable").color(p.amber))
                        .on_hover_text(err.to_string());
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(
                    ui,
                    "Replies",
                    p.secondary_tint(),
                    Lead::None,
                    true,
                    ButtonSpec::CHIP,
                )
                .on_hover_text("Floating reply settings")
                .clicked()
                {
                    self.state.settings.tab = SettingsTab::General;
                    self.set_pane(ui.ctx(), Some(BarPane::Settings));
                }
            });
        });
    }
    pub(super) fn reply_settings(&mut self, ui: &mut egui::Ui) {
        use crate::x11_overlay::replies::Placement;
        let Some(settings) = self.state.base_opts.replies.clone() else {
            return;
        };
        let original = settings.borrow().clone();
        let mut prefs = original.clone();
        let p = self.palette;
        let layout =
            crate::backend::x11::Layout::resolve(&self.state.outputs, &self.state.monitors);
        Frame::new()
            .fill(p.log_bg)
            .stroke(Stroke::new(1., p.border))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.;
                    ui.checkbox(&mut prefs.visible, "Floating replies")
                        .on_hover_text("When hidden, replies are still available in Log");
                    ui.add_enabled_ui(prefs.visible, |ui| {
                        ui.checkbox(&mut prefs.auto_hide, "Auto-hide")
                            .on_hover_text("Fold to the logo after reading. Hover to reveal.");
                    });
                });
                ui.add_enabled_ui(prefs.visible, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Show on").size(12.).color(p.muted));
                        let available = layout
                            .as_ref()
                            .ok()
                            .map(|l| l.regions.as_slice())
                            .unwrap_or_default();
                        let selected = prefs.output.as_deref()
                            .filter(|name| available.iter().any(|o| o.name == *name));
                        let label = if available.len() == 1 {
                            &available[0].name
                        } else {
                            selected.unwrap_or("Follow pointer")
                        };
                        egui::ComboBox::from_id_salt("reply_output")
                            .width(150.)
                            .height(98.)
                            .truncate()
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut prefs.output, None, "Follow pointer");
                                for output in available {
                                    ui.selectable_value(
                                        &mut prefs.output,
                                        Some(output.name.clone()),
                                        &output.name,
                                    );
                                }
                            })
                            .response
                            .on_hover_text(
                                "Follow the pointer when a reply arrives, or pin replies to a shared display",
                            );
                        ui.label(RichText::new("Position").size(12.).color(p.muted));
                        egui::ComboBox::from_id_salt("reply_position")
                            .width(88.)
                            .selected_text(match prefs.placement {
                                Placement::Top => "Top",
                                Placement::Bottom => "Bottom",
                                Placement::Custom(_, _) => "Custom",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut prefs.placement, Placement::Top, "Top");
                                ui.selectable_value(&mut prefs.placement, Placement::Bottom, "Bottom");
                            });
                        ui.label(RichText::new("Text").size(12.).color(p.muted));
                        egui::ComboBox::from_id_salt("reply_font")
                            .width(78.)
                            .selected_text(format!("{} px", prefs.size))
                            .show_ui(ui, |ui| {
                                for n in [14, 17, 20, 23] {
                                    ui.selectable_value(&mut prefs.size, n, format!("{n} px"));
                                }
                            });
                    });
                });
                ui.label(
                    RichText::new(
                        "Drag the logo to pin it. Click to fold or reopen. Hover to reveal the last reply.",
                    )
                    .size(12.)
                    .color(p.muted),
                );
            });
        if prefs != original {
            settings.send_replace(prefs.clone());
            if let Err(e) = prefs.save() {
                self.state.apply_event(SessionEvent::Log(format!(
                    "Saving reply settings failed: {e:#}"
                )));
            }
        }
    }
}

impl BarState {
    pub(super) fn refresh_x11(&mut self) {
        match crate::backend::x11::outputs() {
            Ok(outputs) => self.outputs = outputs,
            Err(err) => {
                self.outputs.clear();
                self.apply_event(SessionEvent::Log(format!(
                    "Could not list displays: {err:#}"
                )));
            }
        }
    }
}
