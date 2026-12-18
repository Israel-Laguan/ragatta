//! Headless Bevy projection of `AppState` + deterministic `seek_and_settle()` capture.
//! The Bevy world is strictly derived: every capture despawns and respawns it from state.

use crate::blob::sha256_hex;
use crate::{CaptureRequest, CaptureResult, RuntimeError};
use bevy::{
    app::SubApps,
    asset::{LoadState, RenderAssetUsages},
    camera::RenderTarget,
    core_pipeline::tonemapping::Tonemapping,
    gltf::GltfMaterialName,
    image::{ImageAddressMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor},
    log::LogPlugin,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::{PollType, TextureFormat},
        renderer::RenderDevice,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    world_serialization::WorldAssetRoot,
};
use ragatta_capture::frame::{HEAD_TOP, LANDMARKS, PlacementObservation};
use ragatta_core::{AppState, AssetDef, BoneTag, BoneTarget, Placement, RenderPassMode, SceneDoc, Vec3Arr};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod bind;
mod cel;
mod clip;
mod gltf_apply;
mod particles;
mod rig;
mod util;

use gltf_apply::PendingGltf;
pub use gltf_apply::apply_ready_gltfs;
use util::{add_variation, box_color, hex_color, mask_collision, mask_color, mask_rgb, resolve_bones, slot_values};

const MAX_LOAD_FRAMES: u32 = 2000;
// S-004: the first two frames compile pipelines; one settle frame is byte-identical on every cut tested. 0 renders an empty frame.
const SETTLE_FRAMES: u32 = 1;
// A scene with no glTF placement skips the load wait, so its meshes reach the GPU one frame later: 1 settle frame renders only the background.
const SETTLE_FRAMES_NO_GLTF: u32 = 2;
const MAX_CAPTURE_FRAMES: u32 = 30;
// Depth pass: 16-bit grey PNG, value = 1 - distance / DEPTH_FAR_M (near white, far black), linear. Ray distance from the eye, not view-space z.
// shortcut: fixed 30 m range (~0.5 mm per level); make it per-scene if a scene is larger.
const DEPTH_FAR_M: f32 = 30.0;

/// T-030: glTF textures are kept render-world only (no CPU copy after upload): -300 MB on the classroom, -1.3 GB with a 4k character, same PNG bytes.
fn gltf_settings(s: &mut bevy::gltf::GltfLoaderSettings) {
    s.load_materials = RenderAssetUsages::RENDER_WORLD;
}

/// Every entity spawned from `AppState`; despawned wholesale on the next capture.
#[derive(Component)]
struct Projected;

type Captured = Arc<Mutex<Option<Result<Vec<u8>, String>>>>;

/// Residency cache: one handle per source file keeps it loaded across rebuilds.
pub type Resident = HashMap<String, UntypedHandle>;

pub struct Studio {
    apps: SubApps,
    resident: Resident,
    /// While set, only this placement is projected (T-060 silhouette pass).
    only: Option<String>,
}

/// A projected placement's root: its id and, for glTF, the node behind each canonical landmark bone, so `observe` can read
/// evaluated joint positions. The rig pass (T-057, T-062) resolves sockets and targets through the same `bone_map`.
#[derive(Component, Clone)]
struct Placed {
    id: String,
    landmarks: Vec<(&'static str, String)>,
    /// The asset's pivot at the placement's scale, in metres: where a socket puts the root relative to the joint.
    pivot: Vec3,
    /// The asset's forward axis (else +Z) in the root's space, for lookAt.
    forward: Vec3,
    bone_map: BTreeMap<String, BoneTarget>,
    /// The evaluated placement (its sockets, lookAt and aimAt).
    placement: Placement,
}

type Tally = HashMap<[u8; 3], (u32, [u32; 4])>;
type Landmarks = std::collections::BTreeMap<String, Option<[f32; 3]>>;

/// Pixel count and `[x0, y0, x1, y1)` bounds of every flat colour in a mask render.
fn tally(png: &[u8]) -> Result<Tally, RuntimeError> {
    let img = image::load_from_memory(png).map_err(|e| RuntimeError::Encode(e.to_string()))?.to_rgb8();
    let mut out = Tally::new();
    for (x, y, px) in img.enumerate_pixels() {
        if px.0 == [0, 0, 0] {
            continue;
        }
        let e = out.entry(px.0).or_insert((0, [x, y, x, y]));
        e.0 += 1;
        e.1 = [e.1[0].min(x), e.1[1].min(y), e.1[2].max(x), e.1[3].max(y)];
    }
    for (_, b) in out.values_mut() {
        b[2] += 1;
        b[3] += 1;
    }
    Ok(out)
}

/// Headless capture never opens a window; in a workspace build with ragatta-app, Bevy has winit compiled in.
trait DisableWinit {
    fn disable_winit(self) -> Self;
}

impl DisableWinit for bevy::app::PluginGroupBuilder {
    #[cfg(feature = "winit")]
    fn disable_winit(self) -> Self {
        self.disable::<bevy::winit::WinitPlugin>()
    }
    #[cfg(not(feature = "winit"))]
    fn disable_winit(self) -> Self {
        self
    }
}

impl Studio {
    pub fn new(fps: u32) -> Self {
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
                .set(RenderPlugin { synchronous_pipeline_compilation: true, ..default() })
                // Absolute source paths are loaded relative to "/".
                .set(AssetPlugin { file_path: "/".into(), ..default() })
                // stdout belongs to CLI JSON output and the MCP stdio stream.
                .disable::<LogPlugin>()
                .build()
                .disable_winit(),
        );
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / fps.max(1) as f64)));
        app.finish();
        app.cleanup();
        Self { apps: std::mem::take(app.sub_apps_mut()), resident: HashMap::new(), only: None }
    }

    fn update(&mut self) {
        let _vulkan = crate::device_use();
        self.apps.update();
        let _ = self.apps.main.world().resource::<RenderDevice>().wgpu_device().poll(PollType::Wait { submission_index: None, timeout: None });
    }

    /// Device-local GPU memory in bytes `(used, budget)`; see `gpu_budget`.
    pub fn gpu_memory(&mut self) -> Option<(u64, u64)> {
        let _vulkan = crate::device_use();
        crate::gpu_budget::read(self.apps.main.world().resource::<RenderDevice>())
    }

    fn world(&mut self) -> &mut World {
        self.apps.main.world_mut()
    }

    /// Deterministic capture, written to `req.out_path`. CelOutline is composed from three renders of the same frame.
    pub fn seek_and_settle(&mut self, state: &AppState, req: &CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        let png = if req.pass == RenderPassMode::CelOutline { self.render_cel(state, req)? } else { self.render(state, req)? };
        if let Some(dir) = req.out_path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&req.out_path, &png)?;
        Ok(CaptureResult { path: req.out_path.clone(), width: req.width, height: req.height, pass: req.pass, sha256: sha256_hex(&png) })
    }

    /// T-060: renders the mask pass of every visible placement, then each one alone (its un-occluded silhouette; a lone placement
    /// needs no second render). Landmark bones come from the full render. Visible fraction: visible / silhouette px.
    /// shortcut: N+1 mask renders. A skip based on surviving bounds is wrong for silhouettes in separate pieces, so none is attempted.
    pub fn observe(&mut self, state: &AppState, width: u32, height: u32) -> Result<Vec<PlacementObservation>, RuntimeError> {
        let placements: Vec<_> = state.effective_placements().into_iter().filter(|p| p.visible).collect();
        if let Some((a, b)) = mask_collision(placements.iter().map(|p| p.id.as_str())) {
            return Err(RuntimeError::MaskCollision(a.into(), b.into()));
        }
        let req = CaptureRequest { width, height, pass: RenderPassMode::SemanticMask, out_path: Default::default() };
        let all = tally(&self.render(state, &req)?)?;
        let mut landmarks = self.landmarks();
        let mut out = Vec::new();
        let lone = placements.len() == 1;
        for p in placements {
            let rgb = mask_rgb(&p.id);
            let (silhouette_px, bounds) = match all.get(&rgb) {
                Some(&(n, b)) if lone => (n, Some(b)),
                _ => {
                    self.only = Some(p.id.clone());
                    let alone = self.render(state, &req).and_then(|png| tally(&png));
                    self.only = None;
                    alone?.get(&rgb).map_or((0, None), |&(n, b)| (n, Some(b)))
                }
            };
            let visible_px = all.get(&rgb).map_or(0, |t| t.0);
            out.push(PlacementObservation { landmarks: landmarks.remove(&p.id), id: p.id, visible_px, silhouette_px, bounds });
        }
        Ok(out)
    }

    /// Evaluated world position of each landmark node, per glTF placement of the last render.
    fn landmarks(&mut self) -> HashMap<String, Landmarks> {
        let world = self.world();
        let roots: Vec<_> = world.query::<(Entity, &Placed)>().iter(world).map(|(e, p)| (e, p.id.clone(), p.landmarks.clone())).collect();
        roots
            .into_iter()
            .map(|(root, id, nodes)| {
                let all = util::descendants(world, root);
                let mut found = Landmarks::new();
                for (bone, node) in nodes {
                    let at = all.iter().copied().find(|&e| world.get::<Name>(e).is_some_and(|n| n.as_str() == node));
                    found.insert(bone.to_string(), at.and_then(|e| world.get::<GlobalTransform>(e)).map(|g| g.translation().to_array()));
                    if let Some(top) = at.filter(|_| bone == "head").and_then(|e| util::mesh_top(world, e)) {
                        found.insert(HEAD_TOP.into(), Some(top));
                    }
                }
                // No skin and none of the nodes: not a rig at all, so report `noSkeleton` rather than `missingBone`.
                let skinned = all.iter().any(|&e| world.get::<bevy::mesh::skinning::SkinnedMesh>(e).is_some());
                (id, (skinned || found.values().any(Option::is_some)).then_some(found))
            })
            .filter_map(|(id, found)| Some((id, found?)))
            .collect()
    }

    fn render_cel(&mut self, state: &AppState, req: &CaptureRequest) -> Result<Vec<u8>, RuntimeError> {
        let mut pass = |p| -> Result<image::DynamicImage, RuntimeError> {
            let png = self.render(state, &CaptureRequest { pass: p, ..req.clone() })?;
            image::load_from_memory(&png).map_err(|e| RuntimeError::Encode(e.to_string()))
        };
        let (pbr, depth, mask) = (pass(RenderPassMode::PbrLit)?, pass(RenderPassMode::Depth)?, pass(RenderPassMode::SemanticMask)?);
        let out = cel::compose(&pbr.to_rgb8(), &depth.to_luma16(), &mask.to_rgb8());
        let mut buf = std::io::Cursor::new(Vec::new());
        out.write_to(&mut buf, image::ImageFormat::Png).map_err(|e| RuntimeError::Encode(e.to_string()))?;
        Ok(buf.into_inner())
    }

    /// One pass: rebuild from state, wait for residency, apply poses, settle, read back as PNG bytes.
    fn render(&mut self, state: &AppState, req: &CaptureRequest) -> Result<Vec<u8>, RuntimeError> {
        let scene = state.active_scene().ok_or(RuntimeError::NoActiveScene)?;
        // Mask and depth are both flat unlit passes: no lights, no textures, black background, no tonemapping.
        let mask = matches!(req.pass, RenderPassMode::SemanticMask | RenderPassMode::Depth);
        let target = self.rebuild(state, scene, req, mask)?;

        let mut frames = 0;
        while !gltf_apply::apply_ready_gltfs(self.world())? {
            frames += 1;
            if frames > MAX_LOAD_FRAMES {
                return Err(RuntimeError::Timeout("glTF residency".into()));
            }
            self.update();
        }
        for _ in 0..(if frames == 0 { SETTLE_FRAMES_NO_GLTF } else { SETTLE_FRAMES }) {
            self.update();
        }

        let captured: Captured = Arc::default();
        let slot = captured.clone();
        let depth = req.pass == RenderPassMode::Depth;
        self.world().spawn(Screenshot::image(target)).observe(move |ev: On<ScreenshotCaptured>| {
            let png = ev.image.clone().try_into_dynamic().map_err(|e| e.to_string()).and_then(|img| {
                let mut buf = std::io::Cursor::new(Vec::new());
                if depth {
                    let f = img.to_rgba32f();
                    let grey = image::ImageBuffer::<image::Luma<u16>, _>::from_fn(f.width(), f.height(), |x, y| {
                        image::Luma([(f.get_pixel(x, y)[0].clamp(0.0, 1.0) * 65535.0).round() as u16])
                    });
                    grey.write_to(&mut buf, image::ImageFormat::Png).map_err(|e| e.to_string())?;
                } else {
                    img.to_rgb8().write_to(&mut buf, image::ImageFormat::Png).map_err(|e| e.to_string())?;
                }
                Ok(buf.into_inner())
            });
            *slot.lock().unwrap() = Some(png);
        });
        for _ in 0..MAX_CAPTURE_FRAMES {
            self.update();
            if let Some(result) = captured.lock().unwrap().take() {
                return result.map_err(RuntimeError::Encode);
            }
        }
        Err(RuntimeError::Timeout("screenshot readback".into()))
    }

    fn rebuild(&mut self, state: &AppState, scene: &SceneDoc, req: &CaptureRequest, mask: bool) -> Result<Handle<Image>, RuntimeError> {
        let world = self.apps.main.world_mut();
        clear_projected(world);

        // Depth is data, not colour: a float target keeps the linear ramp unencoded (Bevy cannot read back Rgba8Unorm).
        let format = if req.pass == RenderPassMode::Depth { TextureFormat::Rgba32Float } else { TextureFormat::Rgba8UnormSrgb };
        let mut image = Image::new_target_texture(req.width, req.height, format, None);
        image.asset_usage = RenderAssetUsages::RENDER_WORLD;
        let target = world.resource_mut::<Assets<Image>>().add(image);

        let bg = if mask { Color::BLACK } else { Color::srgb(0.62, 0.68, 0.74) };
        world.insert_resource(ClearColor(bg));
        world.insert_resource(GlobalAmbientLight { color: Color::WHITE, brightness: if mask { 0.0 } else { 400.0 }, ..default() });

        let cam = &state.active_camera;
        let mut tf = Transform::from_translation(Vec3::from(cam.pos)).looking_at(Vec3::from(cam.target), Vec3::Y);
        tf.rotate_local_z(-cam.roll_deg.to_radians());
        let mut camera = world.spawn((
            Camera3d::default(),
            RenderTarget::from(target.clone()),
            Projection::Perspective(PerspectiveProjection {
                fov: cam.vertical_fov_rad(),
                aspect_ratio: req.width as f32 / req.height as f32,
                near: 0.05,
                far: 500.0,
                ..default()
            }),
            Msaa::Off,
            // Mask colours must reach the PNG unaltered.
            if mask { Tonemapping::None } else { Tonemapping::default() },
            tf,
            Projected,
        ));
        if req.pass == RenderPassMode::Depth {
            camera.insert(DistanceFog { color: Color::BLACK, falloff: FogFalloff::Linear { start: 0.0, end: DEPTH_FAR_M }, ..default() });
        }

        spawn_content(world, &mut self.resident, state, scene, req.pass, self.only.as_deref())?;
        Ok(target)
    }

    fn spawn_placement(
        world: &mut World,
        resident: &mut Resident,
        scene: &SceneDoc,
        asset: Option<&AssetDef>,
        p: &Placement,
        pass: RenderPassMode,
        hidden: bool,
    ) -> Result<(), RuntimeError> {
        let t = &p.transform;
        let rotation = Quat::from_euler(EulerRot::XYZ, t.rot[0], t.rot[1], t.rot[2]);
        // T-049: the asset's pivot point lands on the placement position, turned and scaled with the placement (every asset kind).
        let pivot = asset.map_or(Vec3::ZERO, |a| Vec3::from(a.pivot));
        let tf = Transform { translation: Vec3::from(t.pos) - rotation * (pivot * Vec3::from(t.scale)), rotation, scale: Vec3::from(t.scale) };
        let mask = matches!(pass, RenderPassMode::SemanticMask | RenderPassMode::Depth);
        let mask_c = mask.then(|| if pass == RenderPassMode::Depth { Color::WHITE } else { mask_color(&p.id) });
        let mut mat = |c: Color| {
            world.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial {
                base_color: mask_c.unwrap_or(c),
                unlit: mask,
                perceptual_roughness: 0.9,
                ..default()
            })
        };
        let (floor_m, wall_m, magenta) = (mat(Color::srgb(0.55, 0.5, 0.45)), mat(Color::srgb(0.85, 0.83, 0.78)), mat(Color::srgb(1.0, 0.0, 1.0)));
        let box_m = match asset {
            // Mask and depth passes paint their own colour, so a bad `color` must not fail them.
            Some(a) if a.source_uri == "builtin:box" && !mask => box_color(a, p)?.map_or_else(|| wall_m.clone(), &mut mat),
            _ => wall_m.clone(),
        };
        // A hidden root is projected only because a visible placement depends on it (socket parent or target).
        let vis = if hidden { Visibility::Hidden } else { Visibility::default() };
        let placed = Placed {
            id: p.id.clone(),
            landmarks: vec![],
            pivot: pivot * Vec3::from(t.scale),
            forward: asset.and_then(|a| a.forward_axis).map_or(Vec3::Z, Vec3::from),
            bone_map: asset.map(|a| a.bone_map.clone()).unwrap_or_default(),
            placement: p.clone(),
        };
        let mut meshes = world.resource_mut::<Assets<Mesh>>();

        match asset {
            Some(a) if a.source_uri == "builtin:room" => {
                let floor = meshes.add(Plane3d::default().mesh().size(14.0, 14.0));
                let wall = meshes.add(Cuboid::new(14.0, 4.0, 0.1));
                world.spawn((tf, vis, placed, Projected)).with_children(|c| {
                    c.spawn((Mesh3d(floor), MeshMaterial3d(floor_m)));
                    c.spawn((Mesh3d(wall), MeshMaterial3d(wall_m), Transform::from_xyz(0.0, 2.0, -4.5)));
                });
            }
            Some(a) if a.source_uri == "builtin:box" => {
                // F-010: unit cube resting on y=0; the placement's scale is its size in metres (furniture stand-ins).
                let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
                world.spawn((tf, vis, placed, Projected)).with_children(|c| {
                    c.spawn((Mesh3d(cube), MeshMaterial3d(box_m), Transform::from_xyz(0.0, 0.5, 0.0)));
                });
            }
            Some(a) if !a.source_uri.starts_with("builtin:") => {
                let path = a.source_uri.trim_start_matches('/').to_string();
                // T-030: glTF textures are kept render-world only (no CPU copy after upload): -300 MB on the classroom, -1.3 GB with a 4k character, same PNG bytes.
                let handle: Handle<_> = world
                    .resource::<AssetServer>()
                    .load_builder()
                    .with_settings(gltf_settings)
                    // A PathBuf is never parsed for `#label` syntax, so a `#` in the model path stays part of the file name.
                    .load(bevy::asset::AssetPath::from_path_buf(std::path::PathBuf::from(&path)).with_label(GltfAssetLabel::Scene(0).to_string()));
                let named = p.pose_or_anim.as_ref().and_then(|id| scene.pose(a, id));
                // A baked clip to show: the placement's own, or a pose's `sourceClip` (T-051): frozen at `sampleTimeSec`, else at the
                // placement's `animTimeSec`, which `state_at` advances through a cut. The glTF animation index is looked up by name (B-014).
                let clip_at = match named {
                    Some(np) => np.source_clip.as_ref().map(|c| (c, np.sample_time_sec.or(p.anim_time_sec).unwrap_or(0.0))),
                    None => p.pose_or_anim.as_ref().filter(|id| a.clips.contains(*id)).map(|id| (id, p.anim_time_sec.unwrap_or(0.0))),
                };
                let clip = match clip_at {
                    Some((id, seconds)) => {
                        let i = clip::animation_index(&path, id)?;
                        let label = bevy::asset::AssetPath::from_path_buf(std::path::PathBuf::from(&path)).with_label(GltfAssetLabel::Animation(i).to_string());
                        // Resident like the scene: a clip dropped by a render without this placement would reload the whole file,
                        // and the next render would capture before the reloaded meshes reach the GPU (T-060: lost silhouettes).
                        // The key starts with NUL, which no file path contains, so it cannot collide with a scene or texture entry.
                        let server = world.resource::<AssetServer>().clone();
                        let load = || server.load_builder().with_settings(gltf_settings).load::<AnimationClip>(label.clone()).untyped();
                        let h = resident.entry(format!("\0clip\0{label}")).or_insert_with(load);
                        // A failed load is retried, as for textures, so a fixed file is picked up.
                        if matches!(server.load_state(&*h), LoadState::Failed(_)) {
                            *h = load();
                        }
                        Some((h.clone().typed(), seconds))
                    }
                    None => None,
                };
                resident.entry(path).or_insert_with(|| handle.clone().untyped());
                let server = world.resource::<AssetServer>().clone();
                // Masks are flat colours: skip slot parsing and texture loads.
                let colors = if mask {
                    BTreeMap::new()
                } else {
                    slot_values(a.material_slots.iter().chain(p.material_overrides.iter()), |tex| {
                        // A PathBuf is never parsed for `#label` syntax. A failed handle is reloaded so a fixed file is retried.
                        // T-032: tile (UV > 1 wraps) with linear filtering, like glTF's own default; T-030: no CPU copy after upload.
                        let load = || {
                            let sampler = ImageSamplerDescriptor {
                                address_mode_u: ImageAddressMode::Repeat,
                                address_mode_v: ImageAddressMode::Repeat,
                                ..ImageSamplerDescriptor::linear()
                            };
                            server
                                .load_builder()
                                .with_settings(move |s: &mut ImageLoaderSettings| {
                                    s.sampler = ImageSampler::Descriptor(sampler.clone());
                                    s.asset_usage = RenderAssetUsages::RENDER_WORLD;
                                })
                                .load::<Image>(std::path::PathBuf::from(tex))
                                .untyped()
                        };
                        let h = resident.entry(tex.to_string()).or_insert_with(load);
                        if matches!(server.load_state(&*h), LoadState::Failed(_)) {
                            *h = load();
                        }
                        h.clone().typed()
                    })?
                };
                let mut pose = named.map(|np| resolve_bones(&np.bone_overrides, &a.bone_map)).unwrap_or_default();
                // T-063: seeded offsets add to the pose's own rotation per axis, on top of a clip too (clip time is untouched).
                add_variation(&mut pose, &scene.pose_variation(p), &a.bone_map);
                let root_offset = named.map(|np| np.root_offset).unwrap_or_default();
                let tf = Transform { scale: tf.scale * a.unit_scale, ..tf };
                let rigged = world.contains_resource::<rig::RigPending>();
                world.spawn((
                    tf,
                    vis,
                    WorldAssetRoot(handle.clone()),
                    PendingGltf {
                        handle: handle.untyped(),
                        source_node: a.source_node.clone(),
                        pose,
                        root_offset,
                        colors,
                        mask: mask_c,
                        bind_reset: a.reset_to_bind_pose,
                        // Masks are flat colours per placement: tags would only add noise.
                        tags: if mask {
                            vec![]
                        } else {
                            let node = |t: &BoneTag| a.bone_map.get(&t.bone_name).map_or(t.bone_name.clone(), |b| b.node().to_string());
                            a.bone_tags.iter().filter(|t| p.active_tags.contains(&t.id)).map(|t| (t.clone(), node(t))).collect()
                        },
                        clip,
                        rigged,
                    },
                    Placed { landmarks: LANDMARKS.iter().map(|&b| (b, a.bone_map.get(b).map_or(b, |t| t.node()).to_string())).collect(), ..placed },
                    Projected,
                ));
            }
            _ => {
                // Unknown asset id: visible placeholder instead of silently dropping it.
                let capsule = meshes.add(Capsule3d::new(0.25, 1.2));
                world.spawn((tf, vis, placed, Projected)).with_children(|c| {
                    c.spawn((Mesh3d(capsule), MeshMaterial3d(magenta), Transform::from_xyz(0.0, 0.85, 0.0)));
                });
            }
        }
        Ok(())
    }
}

/// Despawns everything a previous projection spawned.
fn clear_projected(world: &mut World) {
    world.remove_resource::<rig::RigPending>();
    let old: Vec<Entity> = world.query_filtered::<Entity, With<Projected>>().iter(world).collect();
    for e in old {
        if let Ok(em) = world.get_entity_mut(e) {
            em.despawn();
        }
    }
}

/// Lights, placements and particles of the active scene for `pass` (the camera and target are the caller's).
fn spawn_content(
    world: &mut World,
    resident: &mut Resident,
    state: &AppState,
    scene: &SceneDoc,
    pass: RenderPassMode,
    only: Option<&str>,
) -> Result<(), RuntimeError> {
    let mask = matches!(pass, RenderPassMode::SemanticMask | RenderPassMode::Depth);
    if !mask {
        for l in scene.effective_lights(state.active_cut(), state.active_anchor).values() {
            let color = hex_color(&l.color_hex).unwrap_or(Color::WHITE);
            let tf = Transform::from_translation(Vec3::from(l.pos)).looking_at(Vec3::from(l.target), Vec3::Y);
            if l.kind == "point" {
                world.spawn((PointLight { color, intensity: l.intensity * 100_000.0, shadow_maps_enabled: l.cast_shadow, ..default() }, tf, Projected));
            } else {
                world.spawn((DirectionalLight { color, illuminance: l.intensity * 4_000.0, shadow_maps_enabled: l.cast_shadow, ..default() }, tf, Projected));
            }
        }
    }

    let all = state.effective_placements();
    let shown: Vec<bool> = all.iter().map(|p| p.visible && only.is_none_or(|id| id == p.id)).collect();
    let needed = rig_closure(&all, &shown);
    if all.iter().zip(&needed).any(|(p, n)| *n && (!p.sockets.is_empty() || p.look_at.is_some() || p.aim_at.is_some())) {
        world.insert_resource(rig::RigPending);
    }
    for ((p, show), need) in all.iter().zip(&shown).zip(&needed) {
        if *need {
            Studio::spawn_placement(world, resident, scene, state.library.get(&p.asset_id), p, pass, !show)?;
        }
    }
    if !mask {
        particles::spawn(world, &state.particles, Vec3::from(state.active_camera.pos));
    }
    Ok(())
}

/// The shown placements plus, transitively, every socket parent and lookAt/aimAt target they depend on (projected hidden),
/// so a socketed prop still finds its hand in a silhouette pass or under a hidden parent.
fn rig_closure(all: &[Placement], shown: &[bool]) -> Vec<bool> {
    let index: HashMap<&str, usize> = all.iter().enumerate().map(|(i, p)| (p.id.as_str(), i)).collect();
    let mut needed = shown.to_vec();
    let mut stack: Vec<usize> = (0..all.len()).filter(|&i| shown[i]).collect();
    while let Some(i) = stack.pop() {
        let p = &all[i];
        let parents = all.iter().filter(|q| q.sockets.iter().any(|s| s.placement_id == p.id)).map(|q| q.id.as_str());
        let targets = p.look_at.iter().map(|l| &l.target).chain(p.aim_at.iter().map(|a| &a.target)).filter_map(|t| t.bone()).map(|(id, _)| id);
        for j in parents.chain(targets).filter_map(|id| index.get(id).copied()).collect::<Vec<_>>() {
            if !needed[j] {
                needed[j] = true;
                stack.push(j);
            }
        }
    }
    needed
}

/// F-012: projects `state` into a caller-owned world (ragatta-app's live viewport), PBR only, without a camera.
/// glTF placements finish once `apply_ready_gltfs` returns true on a later frame.
pub fn project(world: &mut World, resident: &mut Resident, state: &AppState) -> Result<(), RuntimeError> {
    clear_projected(world);
    let Some(scene) = state.active_scene() else { return Ok(()) };
    world.insert_resource(GlobalAmbientLight { color: Color::WHITE, brightness: 400.0, ..default() });
    spawn_content(world, resident, state, scene, RenderPassMode::PbrLit, None)
}
