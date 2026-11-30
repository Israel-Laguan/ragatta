//! `ragatta-app`: native Linux desktop UI (Asset Studio, Scene Compositor, Photo-Mode HUD) over the shared runtime.
//! F-011 scaffold: a window, the dock layout and a 3D camera confined to the Viewport tab.

mod dock;

use bevy::{
    camera::{CameraOutputMode, Viewport, visibility::RenderLayers},
    prelude::*,
    render::render_resource::BlendState,
    window::PrimaryWindow,
};
use bevy_egui::{EguiContexts, EguiGlobalSettings, EguiPlugin, EguiPrimaryContextPass, PrimaryEguiContext, egui};
use dock::{Dock, Viewer, ViewportRect};
use egui_dock::DockArea;

/// The 3D Photo-Mode camera (the egui camera is separate and draws on top).
#[derive(Component)]
struct SceneCamera;

fn main() {
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.12, 0.12, 0.13)))
        .add_plugins(DefaultPlugins.set(WindowPlugin { primary_window: Some(Window { title: "Ragatta".into(), ..default() }), ..default() }))
        .add_plugins(EguiPlugin::default())
        .init_resource::<Dock>()
        .init_resource::<ViewportRect>()
        .add_systems(Startup, setup)
        .add_systems(EguiPrimaryContextPass, (dock_ui, fit_camera_to_viewport).chain())
        .run();
}

fn setup(mut commands: Commands, mut egui: ResMut<EguiGlobalSettings>) {
    // The primary egui context goes on its own UI camera, so the scene camera can be resized freely.
    egui.auto_create_primary_context = false;
    commands.spawn((SceneCamera, Camera3d::default(), Transform::from_xyz(0.0, 1.6, 4.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y)));
    commands.spawn((DirectionalLight::default(), Transform::from_xyz(-4.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y)));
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

fn dock_ui(mut contexts: EguiContexts, mut dock: ResMut<Dock>, mut rect: ResMut<ViewportRect>) -> Result {
    let ctx = contexts.ctx_mut()?;
    rect.0 = None;
    // A root Ui on the background layer: the dock paints its own tab backgrounds, except the Viewport tab.
    let mut root = egui::Ui::new(ctx.clone(), "dock".into(), egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(ctx.viewport_rect()));
    DockArea::new(&mut dock.0)
        .show_leaf_close_all_buttons(false)
        .show_leaf_collapse_buttons(false)
        .show_inside(&mut root, &mut Viewer { viewport: &mut rect.0 });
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
