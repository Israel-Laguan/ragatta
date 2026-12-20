//! Panels and state of the desktop app, as a library so the panels can be driven headless (egui_kittest) in tests.
//! `main.rs` is the windowed Bevy shell around them.

pub mod assets;
pub mod bookmarks;
pub mod camera;
pub mod cuts;
pub mod dock;
mod events;
pub mod hud;
pub mod inspector_multi;
mod manipulator;
pub mod outliner;
pub mod photo;
pub mod prefs;
mod pressure;
pub mod recovery;
pub mod scene;
pub mod sessions;
pub mod shell;
pub mod viewport;
pub mod viewport_helpers;

use bevy::prelude::*;

/// The editing panels, as one resource so the dock system stays within its parameter budget.
#[derive(Resource)]
pub struct Panels {
    pub assets: assets::AssetPanel,
    pub scene: scene::ScenePanel,
    pub cuts: cuts::CutsPanel,
    pub photo: photo::PhotoPanel,
}

pub fn refresh(mut live: ResMut<viewport::LiveScene>, mut panels: ResMut<Panels>, mut shell: ResMut<shell::Shell>) {
    panels.photo.poll(&mut live);
    live.events.drain();
    if let Some(notice) = live.events.notice.take() {
        shell.status = notice;
    }
    panels.scene.prune_selection(&mut live);
}
