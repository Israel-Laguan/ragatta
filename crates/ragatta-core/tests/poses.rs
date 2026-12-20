//! T-065 scene-local poses and T-063 seeded pose variation, through `reconcile` and `state_at`.

use ragatta_core::*;
use serde_json::json;

/// A walker with a clip, a rig map, and one library pose; a scene with a group of three members and a one-second cut.
fn state() -> AppState {
    let asset: AssetDef = serde_json::from_value(json!({
        "id": "WALKER", "name": "w", "sourceUri": "x.glb", "clips": ["walk"],
        "boneMap": { "head": "Head_06", "shin.L": { "node": "Shin_L", "axes": [2, 1, 0] } },
        "poses": { "stand": { "id": "stand", "label": "Stand", "boneOverrides": { "head": [0, 10, 0] } } }
    }))
    .unwrap();
    let scene: SceneDoc = serde_json::from_value(json!({
        "schemaVersion": 1, "id": "s", "name": "s", "fps": 24,
        "groups": { "crowd": { "id": "crowd", "poseVariation": { "seed": 3, "maxDeg": 8, "joints": ["head", "shin.L"] } } },
        "placements": {
            "a": { "id": "a", "assetId": "WALKER", "group": "crowd", "poseOrAnim": "walk", "animTimeSec": 0.25,
                   "poseVariation": { "seed": 9, "maxDeg": 4, "joints": ["head"] } },
            "b": { "id": "b", "assetId": "WALKER", "group": "crowd", "poseOrAnim": "stand" },
            "c": { "id": "c", "assetId": "WALKER", "group": "crowd" }
        },
        "cuts": [{ "id": "k", "order": 0, "name": "k", "durationFrames": 25, "deterministicSeed": 1,
                   "start": { "camera": { "pos": [0, 1, 5], "target": [0, 1, 0], "focalLengthMm": 35 } },
                   "end": { "camera": { "pos": [0, 1, 5], "target": [0, 1, 0], "focalLengthMm": 35 } } }]
    }))
    .unwrap();
    let s = reconcile(&AppState::default(), Diff::ImportAsset { asset }).unwrap().0;
    reconcile(&s, Diff::LoadScene { scene }).unwrap().0
}

fn pose(id: &str, bones: serde_json::Value) -> NamedPose {
    serde_json::from_value(json!({ "id": id, "label": id, "boneOverrides": bones })).unwrap()
}

#[test]
fn upsert_pose_writes_the_active_scene_and_shadows_the_library() {
    let s = state();
    let s = reconcile(&s, Diff::UpsertPose { asset_id: "WALKER".into(), pose: pose("stand", json!({ "head": [0, -20, 0] })) }).unwrap().0;
    let s = reconcile(&s, Diff::UpsertPose { asset_id: "WALKER".into(), pose: pose("wave", json!({ "head": [5, 0, 0] })) }).unwrap().0;
    let (scene, asset) = (s.active_scene().unwrap(), &s.library["WALKER"]);
    assert_eq!(asset.poses.keys().collect::<Vec<_>>(), ["stand"], "the library gains no pose");
    assert_eq!(asset.poses["stand"].legacy_euler["head"], [0.0, 10.0, 0.0], "the library pose is unchanged");
    assert_eq!(scene.pose(asset, "stand").unwrap().legacy_euler["head"], [0.0, -20.0, 0.0], "the scene pose wins");
    assert_eq!(scene.pose_ids(asset).collect::<Vec<_>>(), ["stand", "wave", "walk"]);

    // A clip pose without a sample keeps playing; a scene override can freeze a library pose id.
    let mut frozen = pose("stand", json!({}));
    (frozen.source_clip, frozen.sample_time_sec) = (Some("walk".into()), Some(0.5));
    let s2 = reconcile(&s, Diff::UpsertPose { asset_id: "WALKER".into(), pose: frozen.clone() }).unwrap().0;
    assert!(!s2.active_scene().unwrap().plays_clip(&s2.library["WALKER"], "stand"));
    frozen.sample_time_sec = None;
    let s2 = reconcile(&s, Diff::UpsertPose { asset_id: "WALKER".into(), pose: frozen }).unwrap().0;
    assert!(s2.active_scene().unwrap().plays_clip(&s2.library["WALKER"], "stand"));

    // Rig validation, a bad clip, non-finite values and a missing scene are refused.
    let clash = pose("x", json!({ "head": [1, 0, 0], "Head_06": [2, 0, 0] }));
    assert!(reconcile(&s, Diff::UpsertPose { asset_id: "WALKER".into(), pose: clash }).is_err());
    let mut bad_clip = pose("x", json!({}));
    bad_clip.source_clip = Some("run".into());
    assert!(reconcile(&s, Diff::UpsertPose { asset_id: "WALKER".into(), pose: bad_clip }).is_err());
    let mut nan = pose("x", json!({}));
    nan.legacy_euler.insert("head".into(), [f32::NAN, 0.0, 0.0]);
    assert!(reconcile(&s, Diff::UpsertPose { asset_id: "WALKER".into(), pose: nan }).is_err());
    let mut no_scene = s.clone();
    no_scene.active_scene_id = None;
    assert!(matches!(reconcile(&no_scene, Diff::UpsertPose { asset_id: "WALKER".into(), pose: pose("x", json!({})) }), Err(ReconcileError::NoActiveScene)));
}

#[test]
fn scene_poses_and_variations_survive_a_save_and_reload() {
    let s = reconcile(&state(), Diff::UpsertPose { asset_id: "WALKER".into(), pose: pose("wave", json!({ "head": [5, 0, 0] })) }).unwrap().0;
    let saved = serde_json::to_string(s.active_scene().unwrap()).unwrap();
    let reloaded = reconcile(&state(), Diff::LoadScene { scene: serde_json::from_str(&saved).unwrap() }).unwrap().0;
    let scene = reloaded.active_scene().unwrap();
    assert_eq!(scene, s.active_scene().unwrap());
    assert_eq!(scene.pose_variation(&scene.placements["a"]), s.active_scene().unwrap().pose_variation(&s.active_scene().unwrap().placements["a"]));

    // A saved scene that breaks the rig, or whose key differs from the pose id, is refused at load.
    let mut bad: serde_json::Value = serde_json::from_str(&saved).unwrap();
    bad["poseOverrides"]["WALKER"]["wave"]["legacyEuler"] = json!({ "head": [1, 0, 0], "Head_06": [2, 0, 0] });
    assert!(reconcile(&state(), Diff::LoadScene { scene: serde_json::from_value(bad).unwrap() }).is_err());
    let mut renamed: serde_json::Value = serde_json::from_str(&saved).unwrap();
    renamed["poseOverrides"]["WALKER"]["wave"]["id"] = json!("other");
    assert!(reconcile(&state(), Diff::LoadScene { scene: serde_json::from_value(renamed).unwrap() }).is_err());
    // Older manifests without the new fields still load, and write nothing new back.
    let old: SceneDoc = serde_json::from_value(json!({ "schemaVersion": 1, "id": "o", "name": "o" })).unwrap();
    let text = serde_json::to_value(&old).unwrap();
    assert!(text.get("poseOverrides").is_none());
}

#[test]
fn group_and_placement_variations_compose_per_placement_id() {
    let s = state();
    let scene = s.active_scene().unwrap();
    let group = scene.groups["crowd"].pose_variation.clone().unwrap();
    let own = scene.placements["a"].pose_variation.clone().unwrap();
    let a = scene.pose_variation(&scene.placements["a"]);
    let (g, o) = (group.offsets("group", "a"), own.offsets("placement", "a"));
    for i in 0..3 {
        assert_eq!(a["head"][i], g["head"][i] + o["head"][i], "group and placement offsets add");
    }
    assert_eq!(a["shin.L"], g["shin.L"], "a joint only the group varies gets the group offset");
    let (b, c) = (scene.pose_variation(&scene.placements["b"]), scene.pose_variation(&scene.placements["c"]));
    assert_ne!(b, c, "members vary by id");

    // Reordering (re-keying the same placements in another insertion order, or adding others) keeps each result.
    let mut reordered = scene.clone();
    let members: Vec<_> = reordered.placements.values().cloned().rev().collect();
    reordered.placements = members.into_iter().map(|p| (p.id.clone(), p)).collect();
    reordered.placements.insert("d".into(), serde_json::from_value(json!({ "id": "d", "assetId": "WALKER", "group": "crowd" })).unwrap());
    for id in ["a", "b", "c"] {
        assert_eq!(reordered.pose_variation(&reordered.placements[id]), scene.pose_variation(&scene.placements[id]), "{id}");
    }
    // Ungrouped, a placement keeps only its own layer.
    let mut alone = scene.placements["a"].clone();
    alone.group = None;
    assert_eq!(scene.pose_variation(&alone), o);
}

#[test]
fn variation_edits_validate_and_leave_clip_sample_times_alone() {
    let s = state();
    let before: Vec<_> = (0..25).map(|f| state_at(&s, "k", f).unwrap().effective_placements()).collect();
    let v = PoseVariation { seed: 1, max_deg: 30.0, joints: vec!["head".into()] };
    let set = |variation| Diff::SetPoseVariation { scene_id: "s".into(), placement_id: "a".into(), variation };
    let s2 = reconcile(&s, set(Some(v.clone()))).unwrap().0;
    assert_eq!(s2.active_scene().unwrap().placements["a"].pose_variation, Some(v));
    for (f, frame) in before.iter().enumerate() {
        let after = state_at(&s2, "k", f as u32).unwrap().effective_placements();
        let times = |ps: &[Placement]| ps.iter().map(|p| p.anim_time_sec).collect::<Vec<_>>();
        assert_eq!(times(&after), times(frame), "frame {f}: clip sample times are unchanged");
    }
    assert!(reconcile(&s, set(Some(PoseVariation { seed: 1, max_deg: 200.0, joints: vec![] }))).is_err());
    let cleared = reconcile(&s2, set(None)).unwrap().0;
    assert!(cleared.active_scene().unwrap().placements["a"].pose_variation.is_none());
    let mut g = s.active_scene().unwrap().groups["crowd"].clone();
    g.pose_variation = Some(PoseVariation { seed: 1, max_deg: f32::INFINITY, joints: vec![] });
    assert!(reconcile(&s, Diff::UpsertGroup { scene_id: "s".into(), group: g }).is_err());
}

#[test]
fn reimporting_an_asset_must_keep_its_scene_poses_valid() {
    let mut on_clip = pose("strut", json!({}));
    on_clip.source_clip = Some("walk".into());
    let s = reconcile(&state(), Diff::UpsertPose { asset_id: "WALKER".into(), pose: on_clip }).unwrap().0;
    let mut replacement = s.library["WALKER"].clone();
    replacement.clips = vec!["run".into()];
    let refused = reconcile(&s, Diff::ImportAsset { asset: replacement.clone() });
    assert!(matches!(refused, Err(ReconcileError::Invalid(_))), "the scene pose's clip would be gone: {refused:?}");
    replacement.clips.push("walk".into());
    assert!(reconcile(&s, Diff::ImportAsset { asset: replacement }).is_ok(), "a compatible replacement is still accepted");

    // A scene loaded while its asset was missing is checked when the asset arrives.
    let scene = s.active_scene().unwrap().clone();
    let orphan = reconcile(&AppState::default(), Diff::LoadScene { scene }).unwrap().0;
    let mut late = s.library["WALKER"].clone();
    late.clips.clear();
    assert!(reconcile(&orphan, Diff::ImportAsset { asset: late }).is_err());
}

#[test]
fn character_and_anchor_morph_aliases_resolve_per_layer() {
    let mut s = state();
    s.library.get_mut("WALKER").unwrap().morph_targets = vec!["Smile".into()];
    let scene = s.scenes.get_mut("s").unwrap();
    scene.character_overrides.insert(
        "guest".into(),
        CharacterDef { id: "guest".into(), asset_id: "WALKER".into(), morph_weights: [("Smile".into(), 0.8)].into(), ..Default::default() },
    );
    let p = scene.placements.get_mut("a").unwrap();
    p.character_id = Some("guest".into());
    p.morph_weights.insert("target0".into(), 0.4);
    let weights = |s: &AppState| s.effective_placements().into_iter().find(|p| p.id == "a").unwrap().morph_weights;
    assert_eq!(weights(&s), [("Smile".into(), 0.4)].into());
    s.active_cut_id = Some("k".into());
    s.scenes.get_mut("s").unwrap().cuts[0].start.placements.entry("a".into()).or_default().morph_weights = Some([("target0".into(), 0.)].into());
    assert_eq!(weights(&s), [("Smile".into(), 0.)].into());
}
