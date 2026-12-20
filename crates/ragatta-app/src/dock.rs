//! Dock layout (egui_dock): the Viewport tab is left transparent and its rect drives the 3D camera's viewport.

use bevy::prelude::*;
use bevy_egui::egui;
use egui_dock::{DockState, NodeIndex, TabViewer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Viewport,
    Library,
    Outliner,
    Inspector,
    Cuts,
    Photo,
}

#[derive(Resource)]
pub struct Dock(pub DockState<Tab>);

impl Default for Dock {
    /// Library | Viewport | Outliner/Inspector, with Cuts and Photo below the viewport.
    fn default() -> Self {
        let mut state = DockState::new(vec![Tab::Viewport]);
        let tree = state.main_surface_mut();
        let [center, _] = tree.split_left(NodeIndex::root(), 0.2, vec![Tab::Library]);
        let [center, _] = tree.split_right(center, 0.75, vec![Tab::Outliner, Tab::Inspector]);
        tree.split_below(center, 0.72, vec![Tab::Cuts, Tab::Photo]);
        Self(state)
    }
}

impl Dock {
    pub fn preset(preset: crate::prefs::LayoutPreset) -> Self {
        match preset {
            crate::prefs::LayoutPreset::Standard => Self::default(),
            crate::prefs::LayoutPreset::WideViewport => {
                let mut state = DockState::new(vec![Tab::Viewport]);
                let tree = state.main_surface_mut();
                let [_, _] = tree.split_right(NodeIndex::root(), 0.85, vec![Tab::Library, Tab::Outliner, Tab::Inspector, Tab::Cuts, Tab::Photo]);
                Self(state)
            }
            crate::prefs::LayoutPreset::Storyboard => {
                let mut state = DockState::new(vec![Tab::Viewport]);
                let tree = state.main_surface_mut();
                let [top, _] = tree.split_below(NodeIndex::root(), 0.55, vec![Tab::Cuts, Tab::Photo]);
                let [_, _] = tree.split_right(top, 0.75, vec![Tab::Outliner, Tab::Inspector, Tab::Library]);
                Self(state)
            }
        }
    }
}

/// Where the Viewport tab was drawn this frame, in egui points; `None` when it is hidden behind another tab.
#[derive(Resource, Default)]
pub struct ViewportRect(pub Option<egui::Rect>);

pub struct Viewer<'a> {
    pub viewport: &'a mut Option<egui::Rect>,
    pub live: &'a mut crate::viewport::LiveScene,
    pub panels: &'a mut crate::Panels,
    pub prefs: &'a crate::prefs::AppPrefs,
    /// Loader opacity (0 = hidden); the spinner shows while the scene loads.
    pub overlay: f32,
    pub hud: &'a mut crate::hud::Hud,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::new(*tab)
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        format!("{tab:?}").into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        match tab {
            Tab::Viewport => {
                let rect = ui.max_rect();
                *self.viewport = Some(rect);
                crate::hud::draw(ui, rect, self.hud);
                self.hud.tool.draw(ui, rect, self.live, &self.panels.scene.selection, self.prefs.grid_snap_m);
                if self.overlay > 0.0 {
                    // The scene camera blurs itself (`viewport_helpers`); the overlay only dims, less so when blurred.
                    let painter = ui.painter();
                    let dim = if self.hud.blur { 110.0 } else { 200.0 };
                    painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha((self.overlay * dim) as u8));
                    if self.live.is_loading() {
                        egui::Spinner::new()
                            .size(36.0)
                            .paint_at(ui, egui::Rect::from_center_size(rect.center() - egui::vec2(0.0, 14.0), egui::vec2(36.0, 36.0)));
                        let text = egui::Color32::from_white_alpha((self.overlay * 230.0) as u8);
                        painter.text(
                            rect.center() + egui::vec2(0.0, 22.0),
                            egui::Align2::CENTER_CENTER,
                            "Loading scene…",
                            egui::FontId::proportional(16.0),
                            text,
                        );
                    }
                }
                crate::hud::pressure(ui, rect, self.live.resources.pressure_level);
                if let Some(e) = &self.live.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, e);
                }
            }
            // The Inspector shows whatever was picked last: an asset (Library) or a placement/light (Outliner).
            Tab::Library => {
                self.panels.assets.library_ui(ui, self.live);
                if self.panels.assets.focus_inspector {
                    self.panels.scene.deselect();
                }
            }
            Tab::Outliner => {
                self.panels.scene.outliner_ui(ui, self.live);
                if self.panels.scene.focus_inspector {
                    self.panels.assets.deselect();
                }
            }
            Tab::Inspector if self.panels.scene.has_selection() => self.panels.scene.inspector_ui_with_snap(ui, self.live, self.prefs.grid_snap_m),
            Tab::Inspector => self.panels.assets.inspector_ui(ui, self.live),
            Tab::Cuts => self.panels.cuts.ui(ui, self.live),
            Tab::Photo => self.panels.photo.ui(ui, self.live),
        }
    }

    // The 3D camera renders under the Viewport tab; painting a background there would hide it.
    fn clear_background(&self, tab: &Tab) -> bool {
        *tab != Tab::Viewport
    }

    fn is_closeable(&self, _tab: &Tab) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layout_has_every_tab_once() {
        let dock = Dock::default();
        let mut tabs: Vec<Tab> = dock.0.iter_all_tabs().map(|(_, t)| *t).collect();
        tabs.sort_by_key(|t| *t as u8);
        assert_eq!(tabs, [Tab::Viewport, Tab::Library, Tab::Outliner, Tab::Inspector, Tab::Cuts, Tab::Photo]);
    }
}
