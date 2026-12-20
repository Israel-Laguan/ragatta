//! S-018 4-rig x 6-claim reproducible verification runner using `CaptureEngine`.
//! Run with: `cargo run -p ragatta-runtime --example s018_verify`

use bevy::prelude::{Mat4, Vec3};
use ragatta_capture::blob::{BlobStore, sha256_hex};
use ragatta_capture::canonical::{check_canonical_fk, extract_skeleton, generate_rig_profile, import_canonical_clip, load_gltf_with_buffers};
use ragatta_capture::ingest::gltf_dependency_paths;
use ragatta_capture::rebake::{Proportions, rebake_character};
use ragatta_core::canonical::{CANONICAL_POSE_PREFIX, CanonicalBone, CanonicalPose};
use ragatta_core::{AppState, AssetKind, ContactConstraint, ContactLimb, Diff, Placement, RigTarget, SceneDoc, Socket, SocketOffsetMode, reconcile};
use ragatta_runtime::CaptureEngine;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Copy the actual CITIZEN-M clothing mesh into a single-mesh glTF fixture for the assembly `skin` slot.
fn make_outfit_fixture(source: &Path, directory: &Path) -> Result<PathBuf, String> {
    let (doc, _) = load_gltf_with_buffers(source)?;
    let clothing_mesh = doc
        .meshes()
        .find(|mesh| mesh.name().is_some_and(|name| name.to_ascii_lowercase().contains("clothing")))
        .ok_or_else(|| "CITIZEN-M has no clothing mesh".to_string())?
        .index();
    let clothing_node = doc
        .nodes()
        .find(|node| node.mesh().is_some_and(|mesh| mesh.index() == clothing_mesh) && node.skin().is_some())
        .ok_or_else(|| "CITIZEN-M clothing mesh is not skinned".to_string())?
        .index();

    let mut json: serde_json::Value = serde_json::to_value(doc.as_json()).map_err(|error| error.to_string())?;
    let nodes = json["nodes"].as_array_mut().ok_or("CITIZEN-M glTF has no nodes")?;
    for (index, node) in nodes.iter_mut().enumerate() {
        if index != clothing_node
            && let Some(object) = node.as_object_mut()
        {
            object.remove("mesh");
            object.remove("skin");
        }
    }

    let source_parent = source.parent().unwrap_or(Path::new("."));
    for dependency in gltf_dependency_paths(source).map_err(|error| error.to_string())? {
        let relative = dependency.strip_prefix(source_parent).map_err(|_| format!("dependency escapes {}", source_parent.display()))?;
        let target = directory.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::copy(dependency, target).map_err(|error| error.to_string())?;
    }

    let path = directory.join("citizen-outfit.gltf");
    std::fs::write(&path, serde_json::to_vec_pretty(&json).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
    Ok(path)
}

struct MeshSurface {
    vertices: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

/// Read the skinned world-space surface of one named mesh in the glTF rest pose.
fn skinned_surface(path: &Path, mesh_name: &str) -> Result<MeshSurface, String> {
    let (doc, buffers) = load_gltf_with_buffers(path)?;
    let nodes: Vec<_> = doc.nodes().collect();
    let mut children = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for node in &nodes {
        let parent = nodes.iter().find(|candidate| candidate.children().any(|child| child.index() == node.index()));
        if let Some(parent) = parent {
            children[parent.index()].push(node.index());
        } else {
            roots.push(node.index());
        }
    }
    let mut globals = vec![Mat4::IDENTITY; nodes.len()];
    let mut stack: Vec<_> = roots.iter().map(|&root| (root, Mat4::IDENTITY)).collect();
    while let Some((index, parent)) = stack.pop() {
        let local = Mat4::from_cols_array_2d(&nodes[index].transform().matrix());
        let global = parent * local;
        globals[index] = global;
        for &child in &children[index] {
            stack.push((child, global));
        }
    }

    let node = nodes
        .iter()
        .find(|node| node.mesh().and_then(|mesh| mesh.name()).is_some_and(|name| name.contains(mesh_name)))
        .ok_or_else(|| format!("{} has no mesh containing `{mesh_name}`", path.display()))?;
    let mesh = node.mesh().ok_or("selected node has no mesh")?;
    let skin = node.skin().ok_or_else(|| format!("mesh `{mesh_name}` is not skinned"))?;
    let joint_nodes: Vec<_> = skin.joints().map(|joint| joint.index()).collect();
    let reader = skin.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
    let inverse_bindposes: Vec<_> = reader
        .read_inverse_bind_matrices()
        .map(|matrices| matrices.map(|matrix| Mat4::from_cols_array_2d(&matrix)).collect())
        .unwrap_or_else(|| vec![Mat4::IDENTITY; joint_nodes.len()]);
    let joint_matrices: Vec<_> = joint_nodes.iter().zip(inverse_bindposes).map(|(&joint, ibm)| globals[joint] * ibm).collect();

    let primitive = mesh.primitives().next().ok_or_else(|| format!("mesh `{mesh_name}` has no primitives"))?;
    if primitive.mode() != gltf::mesh::Mode::Triangles {
        return Err(format!("mesh `{mesh_name}` is not a triangle mesh"));
    }
    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
    let positions: Vec<_> = reader.read_positions().ok_or("POSITION accessor missing")?.map(Vec3::from).collect();
    let joints: Vec<_> = reader.read_joints(0).ok_or("JOINTS_0 accessor missing")?.into_u16().collect();
    let weights: Vec<_> = reader.read_weights(0).ok_or("WEIGHTS_0 accessor missing")?.into_f32().collect();
    if positions.len() != joints.len() || positions.len() != weights.len() {
        return Err(format!("mesh `{mesh_name}` skin attributes have different vertex counts"));
    }
    let vertices = positions
        .iter()
        .zip(joints.iter().zip(weights))
        .map(|(&position, (&joint_ids, joint_weights))| {
            let point = position;
            let (mut out, mut total) = (Vec3::ZERO, 0.0_f32);
            for (joint_id, weight) in joint_ids.into_iter().zip(joint_weights) {
                if weight > 0.0 {
                    let matrix = *joint_matrices.get(joint_id as usize)?;
                    out += matrix.transform_point3(point) * weight;
                    total += weight;
                }
            }
            (total > 0.0).then_some(out / total)
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| format!("mesh `{mesh_name}` has vertices with no resolvable skin weights"))?;
    let indices: Vec<u32> = reader.read_indices().map(|indices| indices.into_u32().collect()).unwrap_or_else(|| (0..vertices.len() as u32).collect());
    let (triangles, remainder) = indices.as_chunks::<3>();
    if !remainder.is_empty() {
        return Err(format!("mesh `{mesh_name}` has an incomplete triangle"));
    }
    Ok(MeshSurface { vertices, triangles: triangles.to_vec() })
}

fn point_triangle_distance(point: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let ab = b - a;
    let ac = c - a;
    let ap = point - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ap.length();
    }
    let bp = point - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return bp.length();
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return (point - (a + ab * (d1 / (d1 - d3)))).length();
    }
    let cp = point - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return cp.length();
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return (point - (a + ac * (d2 / (d2 - d6)))).length();
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return (point - (b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6))))).length();
    }
    let denominator = 1.0 / (va + vb + vc);
    let v = vb * denominator;
    let w = vc * denominator;
    (point - (a + ab * v + ac * w)).length()
}

/// Mean, 95th percentile and maximum per-vertex change in garment distance to the body surface.
fn garment_body_distance_delta(source_garment: &Path, source_body: &Path, baked_garment: &Path, baked_body: &Path) -> Result<(f32, f32, f32), String> {
    let measure = |garment_path: &Path, body_path: &Path| -> Result<Vec<f32>, String> {
        let garment = skinned_surface(garment_path, "clothing")?;
        let body = skinned_surface(body_path, "skin")?;
        if body.triangles.is_empty() {
            return Err("body surface has no triangles".into());
        }
        Ok(garment
            .vertices
            .iter()
            .map(|&point| {
                body.triangles
                    .iter()
                    .map(|triangle| {
                        point_triangle_distance(
                            point,
                            body.vertices[triangle[0] as usize],
                            body.vertices[triangle[1] as usize],
                            body.vertices[triangle[2] as usize],
                        )
                    })
                    .fold(f32::INFINITY, f32::min)
            })
            .collect())
    };
    let original = measure(source_garment, source_body)?;
    let rebaked = measure(baked_garment, baked_body)?;
    if original.len() != rebaked.len() {
        return Err(format!("garment vertex count changed from {} to {}", original.len(), rebaked.len()));
    }
    let mut deltas: Vec<f32> = original.iter().zip(rebaked).map(|(before, after)| (before - after).abs()).collect();
    if deltas.is_empty() {
        return Err("garment mesh has no vertices".into());
    }
    deltas.sort_by(f32::total_cmp);
    let mean = deltas.iter().sum::<f32>() / deltas.len().max(1) as f32;
    let p95 = deltas[((deltas.len().saturating_sub(1)) * 95) / 100];
    Ok((mean, p95, deltas.last().copied().unwrap_or_default()))
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out_dir = root.join("renders/s018-canonical-rig");
    let _ = std::fs::create_dir_all(&out_dir);
    let tmp = tempfile::tempdir().unwrap();
    let blobs = BlobStore::open(tmp.path().join("blobs")).unwrap();

    let rigs = [
        ("CesiumMan", root.join("assets/test/CesiumMan.glb")),
        ("RiggedFigure", root.join("assets/test/RiggedFigure.glb")),
        ("Animated-Human", root.join("input/quaternius-ubc/Animated-Human.glb")),
        ("CITIZEN-M", root.join("input/sketchfab/Low-Poly-Male-7d601a03/scene.gltf")),
    ];

    let pose_json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join("docs/spikes/pose.example.json")).unwrap()).unwrap();
    let sit_pose = CanonicalPose::from_s013_json("sit", "Sit", &pose_json).unwrap();
    let citizen_path = &rigs[3].1;
    let walking_clip = import_canonical_clip(citizen_path, "walking", Some("walking"), None, true, &BTreeMap::new()).unwrap();
    println!("Imported CITIZEN-M walking clip: {} frames, duration {:.3}s", walking_clip.sample_times_sec.len(), walking_clip.duration_sec);

    let engine = CaptureEngine::spawn(24);
    let mut all_passed = true;

    for (name, path) in &rigs {
        if !path.is_file() {
            println!("[SKIP] {name}: missing {}", path.display());
            all_passed = false;
            continue;
        }
        let hash = sha256_hex(&std::fs::read(path).unwrap());
        let skel = extract_skeleton(path).unwrap();
        let profile = generate_rig_profile(path, &BTreeMap::new()).unwrap();

        // Claim 1: Profiles
        let c1 = profile.missing_core_bones.is_empty();
        // Claim 2: Pose FK <= 2 deg
        let fk_pose = check_canonical_fk(&skel, &profile, &sit_pose, 2.0).expect("generated profile should reference nodes in this asset");
        let c2 = fk_pose.passed;
        // Claim 3: Clip FK <= 2 deg at every frame
        let mut max_clip_err = 0.0_f32;
        for &t in &walking_clip.sample_times_sec {
            let r = check_canonical_fk(&skel, &profile, &walking_clip.sample(t), 2.0).expect("generated profile should reference nodes in this asset");
            if r.max_error_deg > max_clip_err {
                max_clip_err = r.max_error_deg;
            }
        }
        let c3 = max_clip_err <= 2.0;

        // Claim 4: Rebake (identity, legs x1.25, arms x0.85, height x0.6, height x1.2)
        let mut asset = ragatta_capture::ingest::asset_from_gltf(path, &blobs).unwrap();
        asset.kind = AssetKind::Character;
        asset.rig_profile = Some(profile.clone());
        let outfit_fixture = if *name == "CITIZEN-M" {
            let fixture_dir = tmp.path().join("citizen-outfit-source");
            std::fs::create_dir_all(&fixture_dir).unwrap();
            let fixture = make_outfit_fixture(path, &fixture_dir).expect("CITIZEN-M clothing mesh should form a skin fixture");
            asset.assembly = Some(
                serde_json::from_value(serde_json::json!({
                    "skeleton": "CITIZEN-M",
                    "slots": {
                        "outfit": {
                            "variants": {
                                "shirt-and-pants": {
                                    "kind": "skin",
                                    "sourceUri": fixture,
                                    "provenance": {
                                        "author": "Loves_Art",
                                        "sourceUrl": "https://sketchfab.com/3d-models/low-poly-male-7d601a034c1c45e68151bddf386e48b3",
                                        "version": "1",
                                        "license": "CC-BY-4.0"
                                    }
                                }
                            }
                        }
                    }
                }))
                .unwrap(),
            );
            Some(fixture)
        } else {
            None
        };
        let mut max_ibm_res = 0.0_f32;
        let mut c4 = true;
        let mut rebaked_legs = None;
        let mut rebaked_identity = None;
        for props in [
            Proportions::default(),
            Proportions { height: 1.0, arms: 1.0, legs: 1.25 },
            Proportions { height: 1.0, arms: 0.85, legs: 1.0 },
            Proportions { height: 0.6, arms: 1.0, legs: 1.0 },
            Proportions { height: 1.2, arms: 1.0, legs: 1.0 },
        ] {
            match rebake_character(&blobs, tmp.path(), &asset, props, None) {
                Ok(res) => {
                    max_ibm_res = max_ibm_res.max(res.ibm_max_residual);
                    if res.ibm_max_residual > 1e-4 || res.asset.bounds.is_none() {
                        c4 = false;
                    }
                    if (props.legs - 1.25).abs() < 1e-5 {
                        rebaked_legs = Some(res.asset);
                    } else if props == Proportions::default() {
                        rebaked_identity = Some(res.asset);
                    }
                }
                Err(e) => {
                    println!("  [{name}] rebake {props:?} error: {e}");
                    c4 = false;
                }
            }
        }

        // Claim 5 & 6: measured outfit/hat seating and contacts (seated + legs x1.25, soles <= 1 cm)
        let leg_asset = rebaked_legs.clone().unwrap_or_else(|| asset.clone());
        let c5_asset = outfit_fixture.as_ref().and(rebaked_identity.clone());
        let scene_asset = c5_asset.clone().unwrap_or_else(|| leg_asset.clone());
        let mut state = AppState::default();
        state = reconcile(&state, Diff::ImportAsset { asset: scene_asset.clone() }).unwrap().0;
        let hat_def: ragatta_core::AssetDef = serde_json::from_value(serde_json::json!({ "id": "HAT", "name": "hat", "sourceUri": "builtin:box" })).unwrap();
        state = reconcile(&state, Diff::ImportAsset { asset: hat_def }).unwrap().0;
        let mut scene = SceneDoc {
            schema_version: 2,
            character_overrides: BTreeMap::new(),
            id: "s018".into(),
            name: "s018".into(),
            fps: 24,
            render_width: 320,
            render_height: 240,
            render_pass: Default::default(),
            placements: BTreeMap::new(),
            groups: BTreeMap::new(),
            lights: BTreeMap::new(),
            cuts: vec![],
            actions: BTreeMap::new(),
            pose_overrides: BTreeMap::new(),
            assembly_overrides: BTreeMap::new(),
            canonical_poses: [("sit".into(), sit_pose.clone())].into(),
            canonical_clips: BTreeMap::new(),
            license_allowlist: None,
            selected_cut_id: None,
            comment: None,
        };
        scene.placements.insert(
            "char".into(),
            Placement {
                id: "char".into(),
                asset_id: scene_asset.id.clone(),
                name: "char".into(),
                transform: Default::default(),
                pose_or_anim: Some(format!("{CANONICAL_POSE_PREFIX}sit")),
                anim_time_sec: None,
                visible: true,
                material_overrides: BTreeMap::new(),
                character_id: None,
                assembly_choices: BTreeMap::new(),
                morph_weights: BTreeMap::new(),
                active_tags: vec![],
                group: None,
                pose_variation: None,
                sockets: vec![],
                look_at: None,
                aim_at: None,
                contacts: vec![
                    ContactConstraint { limb: ContactLimb::LeftFoot, target: RigTarget::Point([0.1, 0.0, 0.2]), pole: None, weight: 1.0, floor_y: Some(0.0) },
                    ContactConstraint { limb: ContactLimb::RightFoot, target: RigTarget::Point([-0.1, 0.0, 0.2]), pole: None, weight: 1.0, floor_y: Some(0.0) },
                ],
            },
        );
        let contact_scene = scene.clone();
        state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
        let head_obs = engine.observe(state.clone(), 320, 240).unwrap();
        let head_obs = head_obs.iter().find(|o| o.id == "char").unwrap();
        let point = |name: &str| head_obs.landmarks.as_ref().and_then(|landmarks| landmarks.get(name)).and_then(|value| *value).map(Vec3::from);
        let head_pos = point("head");
        let head_top = point("head.top");
        let head_size = scene_asset.rig_profile.as_ref().map(|rig| rig.head_size_m).unwrap_or(0.0);
        let mut hat_offset = [0.0, 0.5, 0.0];
        if outfit_fixture.is_some()
            && let (Some(head), Some(top)) = (head_pos, head_top)
            && head_size > 1e-4
        {
            let axes = [("probe-x", [1.0, 0.0, 0.0]), ("probe-y", [0.0, 1.0, 0.0]), ("probe-z", [0.0, 0.0, 1.0])];
            let mut probe_scene = state.active_scene().unwrap().clone();
            probe_scene.placements.get_mut("char").unwrap().sockets = axes
                .iter()
                .map(|(id, offset_m)| Socket {
                    joint: CanonicalBone::Head.crosswalk_name().into(),
                    placement_id: (*id).into(),
                    offset_m: *offset_m,
                    rot_deg: [0.0; 3],
                    offset_mode: SocketOffsetMode::HeadSize,
                })
                .collect();
            for (id, _) in axes {
                let mut probe: Placement = serde_json::from_value(serde_json::json!({ "id": id, "assetId": "HAT" })).unwrap();
                probe.transform.scale = [0.01; 3];
                probe_scene.placements.insert(id.into(), probe);
            }
            let probe_state = reconcile(&state, Diff::LoadScene { scene: probe_scene }).unwrap().0;
            let probes = engine.observe(probe_state, 320, 240).unwrap();
            let basis = axes.map(|(id, _)| {
                probes
                    .iter()
                    .find(|observation| observation.id == id)
                    .and_then(|observation| observation.world_position)
                    .map(|position| (Vec3::from(position) - head) / head_size)
                    .unwrap_or(Vec3::ZERO)
            });
            let target = top - head;
            hat_offset = [basis[0].dot(target) / head_size, basis[1].dot(target) / head_size, basis[2].dot(target) / head_size];
        }

        let mut seated_scene = state.active_scene().unwrap().clone();
        if let Some(character) = seated_scene.placements.get_mut("char") {
            character.sockets = vec![Socket {
                joint: CanonicalBone::Head.crosswalk_name().into(),
                placement_id: "hat".into(),
                offset_m: hat_offset,
                rot_deg: [0.0; 3],
                offset_mode: SocketOffsetMode::HeadSize,
            }];
        }
        let hat_scale = head_size.max(0.01);
        let mut hat: Placement = serde_json::from_value(serde_json::json!({ "id": "hat", "assetId": "HAT" })).unwrap();
        hat.transform.scale = [hat_scale; 3];
        seated_scene.placements.insert("hat".into(), hat);
        state = reconcile(&state, Diff::LoadScene { scene: seated_scene }).unwrap().0;
        let obs = engine.observe(state.clone(), 320, 240).unwrap();
        let char_obs = obs.iter().find(|o| o.id == "char").unwrap();
        let hat_obs = obs.iter().find(|o| o.id == "hat").unwrap();
        let max_sole_err_m = if scene_asset.id == leg_asset.id {
            char_obs.contacts.as_ref().map(|cs| cs.iter().map(|c| c.achieved_pos[1].abs()).fold(0.0_f32, f32::max)).unwrap_or(999.0)
        } else {
            let mut contact_state = reconcile(&state, Diff::ImportAsset { asset: leg_asset.clone() }).unwrap().0;
            let mut rebaked_contact_scene = contact_scene;
            rebaked_contact_scene.placements.get_mut("char").unwrap().asset_id = leg_asset.id.clone();
            contact_state = reconcile(&contact_state, Diff::LoadScene { scene: rebaked_contact_scene }).unwrap().0;
            let contact_obs = engine.observe(contact_state, 320, 240).unwrap();
            contact_obs
                .iter()
                .find(|observation| observation.id == "char")
                .and_then(|observation| observation.contacts.as_ref())
                .map(|contacts| contacts.iter().map(|contact| contact.achieved_pos[1].abs()).fold(0.0_f32, f32::max))
                .unwrap_or(999.0)
        };
        let hat_seat_err_m = match (head_top, hat_obs.world_position) {
            (Some(top), Some(hat_position)) => (Vec3::from(hat_position) - top).length(),
            _ => f32::INFINITY,
        };
        let c5_hat = hat_obs.world_position.is_some() && head_top.is_some() && hat_seat_err_m <= 0.005;
        let garment_delta_m = match (outfit_fixture.as_deref(), c5_asset.as_ref()) {
            (Some(source_outfit), Some(baked_asset)) => baked_asset
                .assembly
                .as_ref()
                .and_then(|assembly| assembly.slots.get("outfit"))
                .and_then(|slot| slot.variants.get("shirt-and-pants"))
                .and_then(|part| match part {
                    ragatta_core::assembly::Component::Skin { source_uri, .. } => Some(Path::new(source_uri)),
                    ragatta_core::assembly::Component::Node { .. } => None,
                })
                .and_then(|baked_outfit| match garment_body_distance_delta(source_outfit, path, baked_outfit, Path::new(&baked_asset.source_uri)) {
                    Ok(delta) => Some(delta),
                    Err(error) => {
                        println!("  [{name}] garment measurement error: {error}");
                        None
                    }
                }),
            _ => None,
        };
        let c5 = if outfit_fixture.is_some() { Some(c5_hat && garment_delta_m.is_some_and(|(_, p95, _)| p95 <= 0.005)) } else { None };
        let c6 = max_sole_err_m <= 0.01;

        let c5_label = c5.map_or("n/a", |passed| if passed { "Pass" } else { "FAIL" });
        let garment_delta_label = garment_delta_m.map_or_else(|| "n/a".into(), |(mean, p95, max)| format!("mean={mean:.4}m p95={p95:.4}m max={max:.4}m"));
        let hat_seat_label = if outfit_fixture.is_some() { format!("{hat_seat_err_m:.4}m") } else { "n/a".into() };
        println!(
            "{name} (sha256: {}): C1={c1} C2={c2} ({:.3}°) C3={c3} ({:.3}°) C4={c4} (ibm={:.2e}) C5={c5_label} (garment Δ={garment_delta_label}, hat gap={hat_seat_label}) C6={c6} (sole={:.4}m)",
            &hash[..12],
            fk_pose.max_error_deg,
            max_clip_err,
            max_ibm_res,
            max_sole_err_m
        );
        all_passed &= c1 && c2 && c3 && c4 && c5.unwrap_or(true) && c6;
    }

    engine.shutdown();
    if !all_passed {
        std::process::exit(1);
    }
}
