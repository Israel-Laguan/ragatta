//! `ragatta-app`: native Linux desktop UI (Asset Studio, Scene Compositor, Photo-Mode HUD) over the shared runtime.
//! The scene camera renders the live `AppState` projection inside the dock's Viewport tab.

use bevy::{
    camera::{CameraOutputMode, Viewport, visibility::RenderLayers},
    prelude::*,
    render::render_resource::BlendState,
    window::PrimaryWindow,
};
use bevy_egui::{EguiContexts, EguiGlobalSettings, EguiPlugin, EguiPrimaryContextPass, PrimaryEguiContext, egui};
use camera::SceneCamera;
use clap::Parser;
use dock::{Dock, Viewer, ViewportRect};
use egui_dock::DockArea;
use ragatta_app::recovery::{self, Recovery};
use ragatta_app::sessions::Sessions;
use ragatta_app::{Panels, assets, camera, dock, hud, shell, viewport, viewport_helpers};
use ragatta_core::{AppState, Diff, load_scene_file, reconcile};
use shell::Shell;
use std::path::PathBuf;

#[derive(Resource, Clone)]
struct PrefsPath(PathBuf);
use viewport::LiveScene;

#[derive(Parser)]
#[command(version, about = "Ragatta desktop app: Asset Studio, Scene Compositor and Photo-Mode")]
struct Args {
    /// Repeat to combine libraries; an id defined twice is an error.
    #[arg(long, default_value = "assets/library.json")]
    library: Vec<PathBuf>,
    /// Scene manifest to open.
    #[arg(long)]
    scene: Option<PathBuf>,
    /// Open this saved session (a scene manifest in --sessions-dir). Not with --scene.
    #[arg(long, conflicts_with = "scene")]
    session: Option<String>,
    /// Directory holding the named sessions (the API's default too).
    #[arg(long, default_value = ragatta_session::DEFAULT_DIR)]
    sessions_dir: PathBuf,
    /// Content-addressed store for imported GLBs (the API's default too).
    #[arg(long, default_value = ".ragatta/blobs")]
    blob_dir: PathBuf,
}

/// Library and optional scene or session, through the same Diffs the API uses. A `--session` is read once and attached.
fn load(args: &Args, sessions: &mut Sessions) -> Result<AppState, String> {
    let mut state = AppState::default();
    let library = ragatta_capture::character::libraries(&args.library)?;
    for asset in library.assets {
        state = reconcile(&state, Diff::ImportAsset { asset }).map_err(|e| e.to_string())?.0;
    }
    for character in library.characters {
        state = reconcile(&state, Diff::ImportCharacter { character }).map_err(|e| e.to_string())?.0;
    }
    if let Some(path) = &args.scene {
        let scene = load_scene_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        state = reconcile(&state, Diff::LoadScene { scene }).map_err(|e| e.to_string())?.0;
    }
    if let Some(name) = &args.session {
        let (scene, stamp) = sessions.store.load_stamped(name).map_err(|e| e.to_string())?;
        state = reconcile(&state, Diff::LoadScene { scene: scene.clone() }).map_err(|e| e.to_string())?.0;
        let active = state.active_scene().cloned().ok_or_else(|| "loaded session has no active scene".to_owned())?;
        sessions.attach_loaded(name, active, stamp);
    }
    Ok(state)
}

fn main() -> Result<(), String> {
    let args = Args::parse();
    let mut sessions = Sessions::new(ragatta_session::SessionStore::new(&args.sessions_dir));
    let mut state = load(&args, &mut sessions)?;
    let blobs = ragatta_capture::blob::BlobStore::open(&args.blob_dir).map_err(|e| format!("{}: {e}", args.blob_dir.display()))?;
    ragatta_capture::character::prepare(&mut state, &blobs).map_err(|e| e.to_string())?;
    let prefs_path = PathBuf::from(".ragatta/app-prefs.json");
    let prefs = ragatta_app::prefs::AppPrefs::load(&prefs_path);
    let shell = Shell { path: args.scene.map(|p| p.display().to_string()).unwrap_or_default(), sessions, ..default() };
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.12, 0.12, 0.13)))
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin { primary_window: Some(Window { title: "Ragatta".into(), ..default() }), ..default() })
                // Library source paths are absolute (resolved at load), as in the capture engine.
                .set(AssetPlugin { file_path: "/".into(), ..default() }),
        )
        .add_plugins((EguiPlugin::default(), viewport_helpers::ViewportHelpers))
        .insert_resource(Dock::preset(prefs.layout_preset))
        .insert_resource(prefs)
        .insert_resource(PrefsPath(prefs_path))
        .init_resource::<ViewportRect>()
        .init_resource::<hud::Hud>()
        .insert_resource(LiveScene::with_blobs(state, blobs.clone()))
        .insert_resource(shell)
        .insert_resource(Panels { assets: assets::AssetPanel::new(blobs), scene: default(), cuts: default(), photo: default() })
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (shell::session_sync, ragatta_app::refresh, camera::input, camera::apply, recovery::prepare, viewport::sync, recovery::publish).chain(),
        )
        .add_systems(Last, (shell::flush_on_exit, save_prefs_on_exit))
        .add_systems(EguiPrimaryContextPass, (hud::compute, dock_ui, viewport_helpers::sync_blur, fit_camera_to_viewport).chain())
        .run();
    Ok(())
}

fn setup(mut commands: Commands, mut egui: ResMut<EguiGlobalSettings>) {
    commands.init_resource::<Recovery>();
    // The primary egui context goes on its own UI camera, so the scene camera can be resized freely.
    egui.auto_create_primary_context = false;
    // Same sky colour as captures; the scene's own lights come from the projection.
    commands.spawn((SceneCamera, Camera3d::default(), Camera { clear_color: ClearColorConfig::Custom(Color::srgb(0.62, 0.68, 0.74)), ..default() }));
    commands.spawn((
        PrimaryEguiContext,
        Camera2d,
        RenderLayers::none(),
        Camera {
            order: 1,
            output_mode: CameraOutputMode::Write { blend_state: Some(BlendState::ALPHA_BLENDING), clear_color: ClearColorConfig::None },
            clear_color: ClearColorConfig::Custom(Color::NONE),
            ..default()
        },
    ));
}

fn save_prefs_on_exit(prefs: Res<ragatta_app::prefs::AppPrefs>, path: Res<PrefsPath>, mut exit: MessageReader<AppExit>) {
    if exit.read().next().is_some()
        && let Err(error) = prefs.save(&path.0)
    {
        eprintln!("could not save app preferences: {error}");
    }
}

#[allow(clippy::too_many_arguments)]
fn dock_ui(
    mut contexts: EguiContexts,
    mut dock: ResMut<Dock>,
    mut rect: ResMut<ViewportRect>,
    mut live: ResMut<LiveScene>,
    mut shell: ResMut<Shell>,
    mut hud: ResMut<hud::Hud>,
    mut recovery: ResMut<Recovery>,
    mut panels: ResMut<Panels>,
    mut prefs: ResMut<ragatta_app::prefs::AppPrefs>,
    prefs_path: Res<PrefsPath>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    for path in ctx.input(|i| i.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect::<Vec<_>>()) {
        panels.assets.dropped(&path, &mut live);
    }
    rect.0 = None;
    shell.update_fade(ctx, live.is_loading());
    shell.shortcuts(ctx, &mut live);
    panels.scene.shortcuts(ctx, &mut live);
    // A root Ui on the background layer: the dock paints its own tab backgrounds, except the Viewport tab.
    let mut root = egui::Ui::new(ctx.clone(), "dock".into(), egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(ctx.viewport_rect()));
    egui::Panel::top("menu").show(&mut root, |ui| {
        shell.menu_bar(ui, &mut live);
        ui.menu_button("Preferences", |ui| {
            let mut changed = false;
            ui.label("Layout");
            for (preset, label) in [
                (ragatta_app::prefs::LayoutPreset::Standard, "Standard"),
                (ragatta_app::prefs::LayoutPreset::WideViewport, "Wide viewport"),
                (ragatta_app::prefs::LayoutPreset::Storyboard, "Storyboard"),
            ] {
                if ui.selectable_value(&mut prefs.layout_preset, preset, label).clicked() {
                    *dock = Dock::preset(preset);
                    changed = true;
                }
            }
            ui.separator();
            ui.label("Grid snap (metres)");
            let mut step = prefs.grid_snap_m.unwrap_or(0.0);
            if ui.add(egui::DragValue::new(&mut step).range(0.0..=100.0).speed(0.05)).changed() {
                prefs.grid_snap_m = (step > 0.0).then_some(step);
                changed = true;
            }
            if changed && let Err(error) = prefs.save(&prefs_path.0) {
                eprintln!("could not save app preferences: {error}");
            }
        });
    });
    DockArea::new(&mut dock.0)
        .show_leaf_close_all_buttons(false)
        .show_leaf_collapse_buttons(false)
        .show_inside(&mut root, &mut Viewer { viewport: &mut rect.0, live: &mut live, panels: &mut panels, prefs: &prefs, overlay: shell.fade, hud: &mut hud });
    recovery.overlay(ctx, &live);
    let focus = std::mem::take(&mut panels.assets.focus_inspector) | std::mem::take(&mut panels.scene.focus_inspector);
    if focus && let Some(tab) = dock.0.find_tab(&dock::Tab::Inspector) {
        let _ = dock.0.set_active_tab(tab);
    }
    Ok(())
}

/// Confines the scene camera to the Viewport tab (physical pixels); off when the tab is hidden.
fn fit_camera_to_viewport(rect: Res<ViewportRect>, window: Single<&Window, With<PrimaryWindow>>, mut camera: Single<&mut Camera, With<SceneCamera>>) {
    let scale = window.scale_factor();
    let max = UVec2::new(window.physical_width(), window.physical_height());
    let fitted = rect.0.and_then(|r| {
        let pos = (Vec2::new(r.min.x, r.min.y) * scale).as_uvec2().min(max);
        let size = (Vec2::new(r.width(), r.height()) * scale).as_uvec2().min(max - pos);
        (size.x > 0 && size.y > 0).then_some(Viewport { physical_position: pos, physical_size: size, ..default() })
    });
    camera.is_active = fitted.is_some();
    camera.viewport = fitted;
}

#[cfg(test)]
mod tests {
    use super::*;
    use ragatta_session::SessionStore;

    #[test]
    fn startup_session_stays_attached_after_undo() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let scene = serde_json::from_value(serde_json::json!({ "schemaVersion": 1, "id": "a", "name": "a" })).unwrap();
        store.create("a", &scene).unwrap();
        let mut sessions = Sessions::new(store);
        let args = Args { library: vec![], scene: None, session: Some("a".into()), sessions_dir: dir.path().to_owned(), blob_dir: dir.path().join("blobs") };
        let mut live = LiveScene::new(load(&args, &mut sessions).unwrap());
        let now = std::time::Instant::now();
        let debounce = ragatta_session::watch::DEBOUNCE;
        assert!(sessions.tick(&mut live, now).is_none());
        live.dispatch(Diff::Undo).unwrap(); // empty history at startup
        assert!(sessions.tick(&mut live, now).is_none());
        assert_eq!(sessions.current(), Some("a"));

        let light = serde_json::from_value(serde_json::json!({
            "id": "L", "kind": "point", "colorHex": "#ffffff", "intensity": 2, "pos": [0, 1, 0]
        }))
        .unwrap();
        live.dispatch(Diff::UpsertLight { scene_id: "a".into(), light }).unwrap();
        assert!(sessions.tick(&mut live, now).is_none());
        sessions.tick(&mut live, now + debounce).unwrap().unwrap();
        assert!(sessions.store.load("a").unwrap().lights.contains_key("L"));

        live.dispatch(Diff::Undo).unwrap();
        assert!(sessions.tick(&mut live, now + debounce).is_none());
        sessions.tick(&mut live, now + debounce * 2).unwrap().unwrap();
        assert_eq!(sessions.store.load("a").unwrap(), scene);
        assert_eq!(sessions.current(), Some("a"));
    }
}
