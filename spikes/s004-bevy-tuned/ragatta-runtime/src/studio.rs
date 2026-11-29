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
    log::LogPlugin,
    prelude::*,
    render::{
        render_resource::{PollType, TextureFormat},
        renderer::RenderDevice,
        view::screenshot::{Screenshot, ScreenshotCaptured},
        RenderPlugin,
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    world_serialization::WorldAssetRoot,
};
use ragatta_core::{AppState, AssetDef, Placement, RenderPassMode, SceneDoc, Vec3Arr};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// S-004 spike only: experiment switches from the `S004` env var (comma-separated tokens).
fn v(tok: &str) -> bool {
    use std::sync::OnceLock;
    static T: OnceLock<Vec<String>> = OnceLock::new();
    T.get_or_init(|| std::env::var("S004").unwrap_or_default().split(',').map(str::to_string).collect()).iter().any(|t| t == tok)
}

fn mark(stage: &str) {
    if v("trace") {
        use std::sync::OnceLock;
        static T0: OnceLock<std::time::Instant> = OnceLock::new();
        let t0 = T0.get_or_init(std::time::Instant::now);
        let rss = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find(|l| l.starts_with("VmRSS")).map(str::to_string)).unwrap_or_default();
        eprintln!("S004 {:>6.0} ms  {stage:<22} {rss}", t0.elapsed().as_secs_f64() * 1000.0);
    }
}

const MAX_LOAD_FRAMES: u32 = 2000;
const SETTLE_DEFAULT: u32 = 3;
const MAX_CAPTURE_FRAMES: u32 = 30;

/// Every entity spawned from `AppState`; despawned wholesale on the next capture.
#[derive(Component)]
struct Projected;

/// A glTF placement whose node-selection / pose / materials still need applying after spawn.
#[derive(Component)]
struct PendingGltf {
    handle: UntypedHandle,
    source_node: Option<String>,
    pose: BTreeMap<String, Vec3Arr>,
    root_offset: Vec3Arr,
    colors: BTreeMap<String, Color>,
    mask: Option<Color>,
}

type Captured = Arc<Mutex<Option<Result<Vec<u8>, String>>>>;

pub struct Studio {
    apps: SubApps,
    /// Residency cache: one handle per source file keeps it loaded across captures.
    resident: HashMap<String, UntypedHandle>,
}

fn hex_color(s: &str) -> Option<Color> {
    Srgba::hex(s.trim_start_matches('#')).ok().map(Color::Srgba)
}

/// Stable per-placement colour for the semantic mask pass.
fn mask_color(id: &str) -> Color {
    let h = sha256_hex(id.as_bytes());
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) | 0x40;
    Color::srgb_u8(b(0), b(2), b(4))
}

fn euler_deg(r: Vec3Arr) -> Quat {
    Quat::from_euler(EulerRot::XYZ, r[0].to_radians(), r[1].to_radians(), r[2].to_radians())
}

fn descendants(world: &World, root: Entity) -> Vec<Entity> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if let Some(children) = world.get::<Children>(e) {
            stack.extend(children.iter());
        }
        out.push(e);
    }
    out
}

impl Studio {
    pub fn new(fps: u32) -> Self {
        mark("new:start");
        let mut app = App::new();
        let mut render = RenderPlugin { synchronous_pipeline_compilation: true, ..default() };
        if v("memusage") {
            use bevy::render::settings::{RenderCreation, WgpuSettings};
            render.render_creation = RenderCreation::Automatic(Box::new(WgpuSettings { memory_hints: bevy::render::settings::MemoryHints::MemoryUsage, ..default() }));
        }
        if v("vulkan") {
            use bevy::render::{renderer::RenderAdapterInfo as _Unused, settings::{Backends, RenderCreation, WgpuSettings}};
            render.render_creation = RenderCreation::Automatic(Box::new(WgpuSettings { backends: Some(Backends::VULKAN), ..default() }));
        }
        let mut asset = AssetPlugin { file_path: "/".into(), ..default() };
        if v("metanever") {
            asset.meta_check = bevy::asset::AssetMetaCheck::Never;
        }
        let pbr = bevy::pbr::PbrPlugin {
            prepass_enabled: !v("noprepass"),
            use_gpu_instance_buffer_builder: !v("nogpupre"),
            add_default_deferred_lighting_plugin: !v("nodeferred"),
            ..default()
        };
        let mut gltf = bevy::gltf::GltfPlugin::default();
        if v("meshcomp") {
            gltf.mesh_compression = bevy::mesh::MeshCompressionArgs::regular();
        }
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
                .set(render)
                // Absolute source paths are loaded relative to "/".
                .set(asset)
                .set(pbr)
                .set(gltf)
                // stdout belongs to CLI JSON output and the MCP stdio stream.
                .disable::<LogPlugin>(),
        );
        for (tok, size) in [("shadow1024", 1024), ("shadow512", 512), ("shadow256", 256)] {
            if v(tok) {
                app.insert_resource(bevy::light::DirectionalLightShadowMap { size });
            }
        }
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / fps.max(1) as f64)));
        mark("plugins added");
        app.finish();
        mark("app.finish (renderer)");
        app.cleanup();
        Self { apps: std::mem::take(app.sub_apps_mut()), resident: HashMap::new() }
    }

    fn update(&mut self) {
        self.apps.update();
        let _ = self
            .apps
            .main
            .world()
            .resource::<RenderDevice>()
            .wgpu_device()
            .poll(PollType::Wait { submission_index: None, timeout: None });
    }

    fn world(&mut self) -> &mut World {
        self.apps.main.world_mut()
    }

    /// Deterministic capture: rebuild from state, wait for residency, apply poses, settle, read back.
    pub fn seek_and_settle(&mut self, state: &AppState, req: &CaptureRequest) -> Result<CaptureResult, RuntimeError> {
        if matches!(req.pass, RenderPassMode::CelOutline | RenderPassMode::Depth) {
            return Err(RuntimeError::UnsupportedPass(req.pass));
        }
        let scene = state.active_scene().ok_or(RuntimeError::NoActiveScene)?;
        let mask = req.pass == RenderPassMode::SemanticMask;
        mark("capture:begin");
        let target = self.rebuild(state, scene, req, mask);
        mark("rebuild (spawned)");

        let mut frames = 0;
        while !self.apply_ready_gltfs()? {
            frames += 1;
            if frames > MAX_LOAD_FRAMES {
                return Err(RuntimeError::Timeout("glTF residency".into()));
            }
            self.update();
        }
        if v("inactive") {
            let w = self.world();
            let cams: Vec<Entity> = w.query_filtered::<Entity, With<Camera>>().iter(w).collect();
            for c in cams {
                w.get_mut::<Camera>(c).unwrap().is_active = true;
            }
        }
        let settle = if v("settle1") { 1 } else if v("settle0") { 0 } else { SETTLE_DEFAULT };
        mark("load loop done");
        for i in 0..settle {
            self.update();
            mark(if i == 0 { "settle frame 1" } else if i == 1 { "settle frame 2" } else { "settle frame 3" });
        }
        if v("trace") {
            eprintln!("S004 load_frames={frames} settle={settle}");
        }

        let captured: Captured = Arc::default();
        let slot = captured.clone();
        self.world().spawn(Screenshot::image(target)).observe(move |ev: On<ScreenshotCaptured>| {
            let png = ev
                .image
                .clone()
                .try_into_dynamic()
                .map_err(|e| e.to_string())
                .and_then(|img| {
                    let mut buf = std::io::Cursor::new(Vec::new());
                    img.to_rgb8().write_to(&mut buf, image::ImageFormat::Png).map_err(|e| e.to_string())?;
                    Ok(buf.into_inner())
                });
            *slot.lock().unwrap() = Some(png);
        });
        mark("loaded+settled");
        for _ in 0..MAX_CAPTURE_FRAMES {
            self.update();
            if let Some(result) = captured.lock().unwrap().take() {
                mark("screenshot captured");
                let png = result.map_err(RuntimeError::Encode)?;
                if let Some(dir) = req.out_path.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(&req.out_path, &png)?;
                return Ok(CaptureResult {
                    path: req.out_path.clone(),
                    width: req.width,
                    height: req.height,
                    pass: req.pass,
                    sha256: sha256_hex(&png),
                });
            }
        }
        Err(RuntimeError::Timeout("screenshot readback".into()))
    }

    fn rebuild(&mut self, state: &AppState, scene: &SceneDoc, req: &CaptureRequest, mask: bool) -> Handle<Image> {
        let world = self.world();
        let old: Vec<Entity> = world.query_filtered::<Entity, With<Projected>>().iter(world).collect();
        for e in old {
            if let Ok(em) = world.get_entity_mut(e) {
                em.despawn();
            }
        }

        let mut image = Image::new_target_texture(req.width, req.height, TextureFormat::Rgba8UnormSrgb, None);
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
            Camera { is_active: !v("inactive"), ..default() },
            // Mask colours must reach the PNG unaltered.
            if mask { Tonemapping::None } else { Tonemapping::default() },
            tf,
            Projected,
        ));
        if v("noindirect") {
            camera.insert(bevy::render::view::NoIndirectDrawing);
        }
        if v("cluster1") {
            camera.insert(bevy::light::cluster::ClusterConfig::Single);
        }

        if !mask {
            for l in scene.lights.values() {
                let color = hex_color(&l.color_hex).unwrap_or(Color::WHITE);
                let tf = Transform::from_translation(Vec3::from(l.pos)).looking_at(Vec3::from(l.target), Vec3::Y);
                if l.kind == "point" {
                    world.spawn((PointLight { color, intensity: l.intensity * 100_000.0, shadow_maps_enabled: l.cast_shadow, ..default() }, tf, Projected));
                } else {
                    // token `casc:<n>:<max distance>`
                    let casc: Option<(usize, f32)> = std::env::var("S004").unwrap_or_default().split(',').find_map(|t| {
                        let mut it = t.strip_prefix("casc:")?.split(':');
                        Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
                    });
                    let mut e = world.spawn((DirectionalLight { color, illuminance: l.intensity * 4_000.0, shadow_maps_enabled: l.cast_shadow, ..default() }, tf, Projected));
                    if let Some((n, d)) = casc {
                        e.insert(bevy::light::CascadeShadowConfigBuilder { num_cascades: n, maximum_distance: d, ..default() }.build());
                    }
                }
            }
        }

        for p in state.effective_placements().into_iter().filter(|p| p.visible) {
            self.spawn_placement(state.library.get(&p.asset_id), &p, mask);
        }
        target
    }

    fn spawn_placement(&mut self, asset: Option<&AssetDef>, p: &Placement, mask: bool) {
        let t = &p.transform;
        let tf = Transform {
            translation: Vec3::from(t.pos),
            rotation: Quat::from_euler(EulerRot::XYZ, t.rot[0], t.rot[1], t.rot[2]),
            scale: Vec3::from(t.scale),
        };
        let mask_c = mask.then(|| mask_color(&p.id));
        let world = self.apps.main.world_mut();
        let mut mat = |c: Color| {
            world.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial {
                base_color: mask_c.unwrap_or(c),
                unlit: mask,
                perceptual_roughness: 0.9,
                ..default()
            })
        };
        let (floor_m, wall_m, magenta) = (mat(Color::srgb(0.55, 0.5, 0.45)), mat(Color::srgb(0.85, 0.83, 0.78)), mat(Color::srgb(1.0, 0.0, 1.0)));
        let mut meshes = world.resource_mut::<Assets<Mesh>>();

        match asset {
            Some(a) if a.source_uri == "builtin:room" => {
                let floor = meshes.add(Plane3d::default().mesh().size(14.0, 14.0));
                let wall = meshes.add(Cuboid::new(14.0, 4.0, 0.1));
                world.spawn((tf, Visibility::default(), Projected)).with_children(|c| {
                    c.spawn((Mesh3d(floor), MeshMaterial3d(floor_m)));
                    c.spawn((Mesh3d(wall), MeshMaterial3d(wall_m), Transform::from_xyz(0.0, 2.0, -4.5)));
                });
            }
            Some(a) if !a.source_uri.starts_with("builtin:") => {
                let path = a.source_uri.trim_start_matches('/').to_string();
                let label = GltfAssetLabel::Scene(0).from_asset(path.clone());
                let handle: Handle<_> = if v("gltfmesh") || v("gltfmat") {
                    let (m, t) = (v("gltfmesh"), v("gltfmat"));
                    world.resource::<AssetServer>().load_builder().with_settings(move |s: &mut bevy::gltf::GltfLoaderSettings| {
                        if m { s.load_meshes = RenderAssetUsages::RENDER_WORLD; }
                        if t { s.load_materials = RenderAssetUsages::RENDER_WORLD; }
                    }).load(label)
                } else {
                    world.resource::<AssetServer>().load(label)
                };
                self.resident.entry(path).or_insert_with(|| handle.clone().untyped());
                let mut colors: BTreeMap<String, Color> =
                    a.material_slots.iter().filter_map(|(k, v)| Some((k.clone(), hex_color(v)?))).collect();
                // shortcut: only `#hex` overrides are applied; texture-URI overrides land with Phase 2 material slots.
                colors.extend(p.material_overrides.iter().filter_map(|(k, v)| Some((k.clone(), hex_color(v)?))));
                let named = p.pose_or_anim.as_ref().and_then(|id| a.poses.get(id));
                let pose = named.map(|np| np.bone_overrides.clone()).unwrap_or_default();
                let root_offset = named.map(|np| np.root_offset).unwrap_or_default();
                let tf = Transform { scale: tf.scale * a.unit_scale, ..tf };
                self.apps.main.world_mut().spawn((
                    tf,
                    Visibility::default(),
                    WorldAssetRoot(handle.clone()),
                    PendingGltf { handle: handle.untyped(), source_node: a.source_node.clone(), pose, root_offset, colors, mask: mask_c },
                    Projected,
                ));
            }
            _ => {
                // Unknown asset id: visible placeholder instead of silently dropping it.
                let capsule = meshes.add(Capsule3d::new(0.25, 1.2));
                world.spawn((tf, Visibility::default(), Projected)).with_children(|c| {
                    c.spawn((Mesh3d(capsule), MeshMaterial3d(magenta), Transform::from_xyz(0.0, 0.85, 0.0)));
                });
            }
        }
    }

    /// Applies node selection, pose and materials to glTF placements whose scene has spawned.
    /// Returns true once none are pending.
    fn apply_ready_gltfs(&mut self) -> Result<bool, RuntimeError> {
        let world = self.world();
        let pending: Vec<Entity> = world.query_filtered::<Entity, With<PendingGltf>>().iter(world).collect();
        let mut all_done = true;
        for root in pending {
            let p = world.get::<PendingGltf>(root).expect("queried");
            if let LoadState::Failed(err) = world.resource::<AssetServer>().load_state(&p.handle) {
                return Err(RuntimeError::Asset(err.to_string()));
            }
            let all = descendants(world, root);
            let named = |w: &World, name: &str| all.iter().copied().find(|&e| w.get::<Name>(e).is_some_and(|n| n.as_str() == name));
            let node = match &p.source_node {
                Some(n) => named(world, n),
                None => (all.len() > 1).then_some(root),
            };
            let Some(node) = node else {
                all_done = false;
                continue;
            };
            let PendingGltf { pose, root_offset, colors, mask, source_node, .. } = world.entity_mut(root).take::<PendingGltf>().expect("queried");

            if source_node.is_some() {
                let parent = world.get::<ChildOf>(node).map(|c| c.parent());
                let siblings: Vec<Entity> = parent.and_then(|pa| world.get::<Children>(pa)).map(|c| c.iter().filter(|&e| e != node).collect()).unwrap_or_default();
                for s in siblings {
                    world.entity_mut(s).insert(Visibility::Hidden);
                }
                // The placement transform positions the model; keep its authored height/scale.
                if let Some(mut t) = world.get_mut::<Transform>(node) {
                    t.translation.x = 0.0;
                    t.translation.z = 0.0;
                }
            }
            if let Some(mut t) = world.get_mut::<Transform>(node) {
                t.translation += Vec3::from(root_offset);
            }
            for &e in &all {
                let joint = world.get::<Name>(e).and_then(|n| pose.get(n.as_str())).copied();
                if let (Some(r), Some(mut t)) = (joint, world.get_mut::<Transform>(e)) {
                    t.rotation *= euler_deg(r);
                }
                let slot = world.get::<GltfMaterialName>(e).map(|m| m.0.clone());
                let current = world.get::<MeshMaterial3d<StandardMaterial>>(e).map(|m| m.0.clone());
                let Some(current) = current else { continue };
                let color = mask.or_else(|| slot.and_then(|s| colors.get(&s).copied()));
                if let Some(color) = color {
                    let mut mats = world.resource_mut::<Assets<StandardMaterial>>();
                    let mut m = mats.get(&current).cloned().unwrap_or_default();
                    m.base_color = color;
                    m.unlit = mask.is_some();
                    if mask.is_some() {
                        m.base_color_texture = None;
                    }
                    let h = mats.add(m);
                    world.entity_mut(e).insert(MeshMaterial3d(h));
                }
            }
        }
        Ok(all_done)
    }
}
