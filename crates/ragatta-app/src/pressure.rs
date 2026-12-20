//! Preflight the same diff and policy as the bus. Dispatch still samples the system again.
use crate::viewport::LiveScene;
use bevy_egui::egui;
use ragatta_core::{Diff, ResourcePolicy};

impl LiveScene {
    pub fn gate(&self, diff: &Diff) -> Result<(), String> {
        ragatta_core::can_edit(&self.state, &self.statuses)?;
        ResourcePolicy::can_accept_diff(&self.state, diff, &self.resources).map_err(|e| e.to_string())
    }

    pub fn load_gate(&self) -> Result<(), String> {
        ragatta_core::can_load_scene(&self.state, &self.statuses)?;
        ResourcePolicy::can_allocate(&self.resources).map_err(|e| e.to_string())
    }
}

pub(crate) fn button(ui: &mut egui::Ui, label: &str, gate: Result<(), String>) -> egui::Response {
    let response = ui.add_enabled(gate.is_ok(), egui::Button::new(label));
    match gate {
        Err(reason) => response.on_disabled_hover_text(reason),
        Ok(()) => response,
    }
}
