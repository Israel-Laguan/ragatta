//! Viewport helpers (T-043): depth-tested world axes, origin marker and ground grid as Bevy gizmos, and the loader blur
//! as a fullscreen post-process on the scene camera. App-only: the headless capture never builds this plugin.

use crate::{Panels, camera::SceneCamera, hud::Hud, scene::Sel, shell::Shell};
use bevy::{
    asset::embedded_asset,
    camera::primitives::Aabb,
    core_pipeline::fullscreen_material::{FullscreenMaterial, FullscreenMaterialPlugin},
    prelude::*,
    render::{RenderApp, extract_component::ExtractComponent, render_resource::ShaderType},
    shader::ShaderRef,
};
use ragatta_runtime::live::Placed;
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
        app.init_resource::<SelectionBounds>().add_systems(PostUpdate, measure_selected.after(TransformSystems::Propagate));
        embedded_asset!(app, "shaders/loader_blur.wgsl");
        app.add_plugins(FullscreenMaterialPlugin::<LoaderBlur>::default()).add_systems(Update, (draw_gizmos, highlight_selection));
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

/// World-space min/max of a local `Aabb` under `gt` (the box of its eight transformed corners).
fn world_bounds(aabb: &Aabb, gt: &GlobalTransform) -> (Vec3, Vec3) {
    let (c, h) = (Vec3::from(aabb.center), Vec3::from(aabb.half_extents));
    (0..8)
        .map(|i| {
            gt.transform_point(c + h * Vec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 }))
        })
        .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)))
}

#[derive(Resource, Default)]
struct SelectionBounds(std::collections::HashMap<Entity, (Vec3, Vec3)>);
fn measure_selected(world: &mut World) {
    let selected = world.resource::<Panels>().scene.selection.clone();
    let values = world
        .query::<(Entity, &Placed)>()
        .iter(world)
        .filter(|(_, p)| selected.contains(&Sel::Placement(p.id.clone())))
        .filter_map(|(e, _)| ragatta_runtime::live::evaluated_bounds(world, e, None).map(|(b, _)| (e, (b.min.into(), b.max.into()))))
        .collect();
    world.resource_mut::<SelectionBounds>().0 = values;
}

/// T-073: an orange box around each selected placement (the union of its meshes' bounds).
// shortcut: axis-aligned box from bind-pose mesh bounds, placements only (not lights or groups); use skinned bounds / outlines if it reads badly.
fn highlight_selection(
    panels: Res<Panels>,
    roots: Query<(Entity, &Placed)>,
    children: Query<&Children>,
    meshes: Query<(&Aabb, &GlobalTransform, &InheritedVisibility)>,
    bounds: Res<SelectionBounds>,
    mut gizmos: Gizmos,
) {
    for sel in &panels.scene.selection {
        let Sel::Placement(id) = sel else { continue };
        let Some((root, _)) = roots.iter().find(|(_, p)| &p.id == id) else { continue };
        let (lo, hi) = bounds.0.get(&root).copied().unwrap_or_else(|| {
            std::iter::once(root)
                .chain(children.iter_descendants(root))
                .filter_map(|e| meshes.get(e).ok())
                // sourceNode assets hide their sibling objects under the same root: skip what is not shown.
                .filter(|(_, _, vis)| vis.get())
                .map(|(a, gt, _)| world_bounds(a, gt))
                .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), (l, h)| (lo.min(l), hi.max(h)))
        });
        if lo.cmple(hi).all() {
            gizmos.cube(Transform::from_translation((lo + hi) / 2.0).with_scale(hi - lo), Color::srgb(1.0, 0.6, 0.1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_follow_the_transform() {
        let aabb = Aabb { center: Vec3::ZERO.into(), half_extents: Vec3::new(1.0, 2.0, 3.0).into() };
        let gt = GlobalTransform::from(Transform::from_translation(Vec3::new(10.0, 0.0, 0.0)).with_scale(Vec3::splat(2.0)));
        assert_eq!(world_bounds(&aabb, &gt), (Vec3::new(8.0, -4.0, -6.0), Vec3::new(12.0, 4.0, 6.0)));
    }
}
