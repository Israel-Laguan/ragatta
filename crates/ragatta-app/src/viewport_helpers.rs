//! Viewport helpers (T-043): depth-tested world axes, origin marker and ground grid as Bevy gizmos, and the loader blur
//! as a fullscreen post-process on the scene camera. App-only: the headless capture never builds this plugin.

use crate::{camera::SceneCamera, hud::Hud, shell::Shell};
use bevy::{
    asset::embedded_asset,
    core_pipeline::fullscreen_material::{FullscreenMaterial, FullscreenMaterialPlugin},
    prelude::*,
    render::{RenderApp, extract_component::ExtractComponent, render_resource::ShaderType},
    shader::ShaderRef,
};
use std::f32::consts::FRAC_PI_2;

/// Blur radius in pixels at full loader opacity.
const MAX_BLUR_PX: f32 = 12.0;
/// Faint axis lines reach this far each way; the bright part is the first metre on the positive side.
const AXIS_REACH_M: f32 = 50.0;
const GRID_CELLS: u32 = 40;

#[derive(Component, ExtractComponent, Clone, Copy, ShaderType, Default)]
#[extract_app(RenderApp)]
pub struct LoaderBlur {
    radius_px: f32,
}

impl FullscreenMaterial for LoaderBlur {
    fn fragment_shader() -> ShaderRef {
        "embedded://ragatta_app/shaders/loader_blur.wgsl".into()
    }
}

pub struct ViewportHelpers;

impl Plugin for ViewportHelpers {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "shaders/loader_blur.wgsl");
        app.add_plugins(FullscreenMaterialPlugin::<LoaderBlur>::default()).add_systems(Update, draw_gizmos);
    }
}

/// Axes: faint full lines, bright first metre; origin marker; one-metre grid on the ground. Gizmos are depth-tested by default.
fn draw_gizmos(hud: Res<Hud>, mut gizmos: Gizmos) {
    if hud.grid {
        let ground = Isometry3d::from_rotation(Quat::from_rotation_x(FRAC_PI_2));
        gizmos.grid(ground, UVec2::splat(GRID_CELLS), Vec2::ONE, Color::srgba(1.0, 1.0, 1.0, 0.18));
    }
    if hud.axes {
        for (dir, color) in [(Vec3::X, Srgba::rgb(0.9, 0.27, 0.27)), (Vec3::Y, Srgba::rgb(0.35, 0.78, 0.35)), (Vec3::Z, Srgba::rgb(0.31, 0.55, 0.94))] {
            gizmos.line(-dir * AXIS_REACH_M, dir * AXIS_REACH_M, color.with_alpha(0.45));
            gizmos.line(Vec3::ZERO, dir, color);
        }
        gizmos.sphere(Isometry3d::IDENTITY, 0.04, Color::WHITE);
    }
}

/// Blur strength follows the loader fade; the component is removed when nothing is blurred so the pass does not run.
pub fn sync_blur(mut commands: Commands, hud: Res<Hud>, shell: Res<Shell>, camera: Single<(Entity, Option<&LoaderBlur>), With<SceneCamera>>) {
    let (entity, current) = *camera;
    let radius_px = if hud.blur { shell.fade * MAX_BLUR_PX } else { 0.0 };
    match (radius_px > 0.0, current.is_some()) {
        (true, _) => {
            commands.entity(entity).insert(LoaderBlur { radius_px });
        }
        (false, true) => {
            commands.entity(entity).remove::<LoaderBlur>();
        }
        (false, false) => {}
    }
}
