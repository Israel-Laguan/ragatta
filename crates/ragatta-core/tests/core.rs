use ragatta_core::*;
use std::path::Path;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn loaded() -> AppState {
    let mut s = AppState::default();
    for a in load_library_file(&root().join("assets/library.json")).unwrap() {
        s = reconcile(&s, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let scene = load_scene_file(&root().join("docs/schemas/scene-manifest.example.json")).unwrap();
    reconcile(&s, Diff::LoadScene { scene }).unwrap().0
}

fn placement(id: &str, asset: &str) -> Placement {
    serde_json::from_value(serde_json::json!({ "id": id, "assetId": asset })).unwrap()
}

#[test]
fn manifest_round_trips() {
    let path = root().join("docs/schemas/scene-manifest.example.json");
    let scene = load_scene_file(&path).unwrap();
    assert_eq!(scene.placements.len(), 15); // room, 2 students, 12 boxes (T-034)
    assert_eq!(scene.cuts.len(), 2);
    assert_eq!(scene.render_pass, RenderPassMode::CelOutline);
    let again: SceneDoc = serde_json::from_str(&serde_json::to_string(&scene).unwrap()).unwrap();
    assert_eq!(scene, again);
}

#[test]
fn load_scene_sets_active_scene_and_first_cut_camera() {
    let s = loaded();
    assert_eq!(s.active_scene_id.as_deref(), Some("classroom_demo"));
    assert_eq!(s.active_camera.focal_length_mm, 35.0);
    assert_eq!(s.library.len(), 8); // 3 M1 assets + ENV-BOX + FX-SPRITE + 3 Sketchfab assets
}

#[test]
fn load_scene_selects_the_first_ordered_cut_when_selection_is_missing_or_stale() {
    let base = loaded();
    let mut scene = base.active_scene().unwrap().clone();
    let first = scene.cuts.iter().min_by_key(|cut| cut.order).unwrap().id.clone();
    for selected in [None, Some("removed".to_owned())] {
        scene.selected_cut_id = selected;
        let state = reconcile(&base, Diff::LoadScene { scene: scene.clone() }).unwrap().0;
        assert_eq!(state.active_cut_id.as_deref(), Some(first.as_str()));
        assert_eq!(state.active_scene().unwrap().selected_cut_id.as_deref(), Some(first.as_str()));
    }
}

#[test]
fn fov_matches_optics() {
    let cam = CameraDef { focal_length_mm: 50.0, ..Default::default() };
    assert!((cam.vertical_fov_rad().to_degrees() - 26.99).abs() < 0.01);
    let tele = CameraDef { focal_length_mm: 135.0, ..Default::default() };
    assert!(tele.vertical_fov_rad() < cam.vertical_fov_rad());
}

#[test]
fn switch_cut_applies_camera_and_anchor_overrides() {
    let base = loaded();
    let mut scene = base.active_scene().unwrap().clone();
    let first = scene.cuts.iter_mut().find(|cut| cut.id == "CUT-01").unwrap();
    for anchor in [&mut first.start, &mut first.end] {
        anchor.placements.insert("pl_observer".into(), PlacementOverride { visible: Some(true), ..Default::default() });
    }
    scene.selected_cut_id = Some("CUT-01".into());
    let s = reconcile(&base, Diff::LoadScene { scene }).unwrap().0;
    let visible = |s: &AppState| s.effective_placements().iter().find(|p| p.id == "pl_observer").unwrap().visible;
    assert!(visible(&s));
    let (s, fx) = reconcile(&s, Diff::SwitchCut { cut_id: "CUT-02".into(), anchor: CutAnchorMode::Start, hard_cut: true }).unwrap();
    assert_eq!(s.active_camera.focal_length_mm, 135.0);
    assert!(!visible(&s));
    assert!(fx.contains(&SideEffect::SyncCamera));
    assert!(matches!(
        reconcile(&s, Diff::SwitchCut { cut_id: "NOPE".into(), anchor: CutAnchorMode::End, hard_cut: false }),
        Err(ReconcileError::UnknownCut(_))
    ));
}

#[test]
fn placement_diffs() {
    let s = loaded();
    let sid = "classroom_demo".to_string();
    let (s, _) = reconcile(&s, Diff::AddPlacement { scene_id: sid.clone(), placement: placement("pl_x", "CHAR-STUDENT-A") }).unwrap();
    assert_eq!(
        reconcile(&s, Diff::AddPlacement { scene_id: sid.clone(), placement: placement("pl_x", "CHAR-STUDENT-A") }).unwrap_err(),
        ReconcileError::DuplicatePlacement("pl_x".into())
    );
    assert!(matches!(
        reconcile(&s, Diff::AddPlacement { scene_id: sid.clone(), placement: placement("pl_y", "MISSING") }),
        Err(ReconcileError::UnknownAsset(_))
    ));
    let t = Transform3D { pos: [1.0, 0.0, 2.0], ..Default::default() };
    let (s, _) = reconcile(&s, Diff::UpdateTransform { scene_id: sid.clone(), placement_id: "pl_x".into(), transform: t.clone() }).unwrap();
    let (s, _) =
        reconcile(&s, Diff::SetPose { scene_id: sid.clone(), placement_id: "pl_x".into(), pose_or_anim: "seated_sketching".into(), anim_time_sec: None })
            .unwrap();
    let (s, _) = reconcile(&s, Diff::SetVisible { scene_id: sid.clone(), placement_id: "pl_x".into(), visible: false }).unwrap();
    let (s, _) =
        reconcile(&s, Diff::SetMaterialOverride { scene_id: sid.clone(), placement_id: "pl_x".into(), slot: "Skin".into(), value: "#FF0000".into() }).unwrap();
    let p = &s.scenes[&sid].placements["pl_x"];
    assert_eq!(p.transform, t);
    assert_eq!(p.pose_or_anim.as_deref(), Some("seated_sketching"));
    assert!(!p.visible);
    assert_eq!(p.material_overrides["Skin"], "#FF0000");
    let bad = Transform3D { pos: [f32::NAN, 0.0, 0.0], ..Default::default() };
    assert!(reconcile(&s, Diff::UpdateTransform { scene_id: sid.clone(), placement_id: "pl_x".into(), transform: bad }).is_err());
    let (s, fx) = reconcile(&s, Diff::RemovePlacement { scene_id: sid.clone(), placement_id: "pl_x".into() }).unwrap();
    assert_eq!(fx, vec![SideEffect::DespawnPlacement { placement_id: "pl_x".into() }]);
    assert!(!s.scenes[&sid].placements.contains_key("pl_x"));
}

#[test]
fn camera_validation_and_save_to_cut() {
    let s = loaded();
    let bad = CameraDef { focal_length_mm: 0.0, ..Default::default() };
    assert!(matches!(reconcile(&s, Diff::SetActiveCamera { camera: bad }), Err(ReconcileError::InvalidCamera(_))));
    let same = CameraDef { pos: [1.0; 3], target: [1.0; 3], ..Default::default() };
    assert!(reconcile(&s, Diff::SetActiveCamera { camera: same }).is_err());
    let cam = CameraDef { focal_length_mm: 85.0, ..Default::default() };
    let (s, _) = reconcile(&s, Diff::SetActiveCamera { camera: cam.clone() }).unwrap();
    let (s, _) = reconcile(&s, Diff::SaveCameraToCut { cut_id: "CUT-01".into(), anchor: CutAnchorMode::End }).unwrap();
    let cut = s.active_scene().unwrap().cuts.iter().find(|c| c.id == "CUT-01").unwrap();
    assert_eq!(cut.end.camera, cam);
    let framed = CameraDef { pos: [2.0, 1.5, 4.0], ..cam.clone() };
    assert!(
        reconcile(
            &s,
            Diff::SetCutCamera { cut_id: "CUT-01".into(), anchor: CutAnchorMode::Start, camera: CameraDef { focal_length_mm: 0.0, ..framed.clone() } }
        )
        .is_err()
    );
    let (s, _) = reconcile(&s, Diff::SetCutCamera { cut_id: "CUT-01".into(), anchor: CutAnchorMode::Start, camera: framed.clone() }).unwrap();
    let cut = s.active_scene().unwrap().cuts.iter().find(|c| c.id == "CUT-01").unwrap();
    assert_eq!((&cut.start.camera, &cut.end.camera, &s.active_camera), (&framed, &cam, &cam));
    let (s, _) = reconcile(&s, Diff::SetRenderPass { pass: RenderPassMode::SemanticMask }).unwrap();
    assert_eq!(s.render_pass, RenderPassMode::SemanticMask);
}

#[test]
fn library_diffs() {
    let s = loaded();
    let pose: NamedPose = serde_json::from_value(serde_json::json!({ "id": "standing", "label": "Standing" })).unwrap();
    let (s, _) = reconcile(&s, Diff::UpsertPose { asset_id: "CHAR-STUDENT-A".into(), pose }).unwrap();
    assert!(s.active_scene().unwrap().pose_overrides["CHAR-STUDENT-A"].contains_key("standing"), "T-065: pose edits are scene-local");
    assert!(!s.library["CHAR-STUDENT-A"].poses.contains_key("standing"));
    let tag: BoneTag = serde_json::from_value(serde_json::json!({
        "id": "collar_prop", "boneName": "spine.004", "shape": "band", "colorHex": "#f00", "offset": [0,0,0], "scale": [1,1,1]
    }))
    .unwrap();
    let (s, _) = reconcile(&s, Diff::UpsertBoneTag { asset_id: "CHAR-STUDENT-A".into(), tag: tag.clone() }).unwrap();
    let (s, _) = reconcile(&s, Diff::UpsertBoneTag { asset_id: "CHAR-STUDENT-A".into(), tag }).unwrap();
    assert_eq!(s.library["CHAR-STUDENT-A"].bone_tags.len(), 1);
    assert!(reconcile(&s, Diff::Undo).is_err());
}

#[test]
fn undo_redo_and_checkpoint() {
    let s0 = loaded();
    let mut h = History::default();
    let (same, fx) = h.apply(&s0, Diff::Undo).unwrap();
    assert_eq!(same, s0);
    assert!(fx.is_empty());
    let cam = CameraDef { focal_length_mm: 85.0, ..Default::default() };
    let (s1, _) = h.apply(&s0, Diff::SetActiveCamera { camera: cam }).unwrap();
    let watch = h.watch_undo().unwrap();
    h.clone().apply(&s1, Diff::Undo).unwrap();
    assert!(!watch.was_undone(), "a cloned history has its own undo stack");
    let (s2, _) = h.apply(&s1, Diff::SetRenderPass { pass: RenderPassMode::Depth }).unwrap();
    let (u1, _) = h.apply(&s2, Diff::Undo).unwrap();
    assert_eq!(u1, s1);
    assert!(!watch.was_undone(), "undo of a later edit keeps the watched change");
    let (u0, _) = h.apply(&u1, Diff::Undo).unwrap();
    assert_eq!(u0, s0);
    assert!(watch.was_undone());
    let (r1, _) = h.apply(&u0, Diff::Redo).unwrap();
    assert_eq!(r1, s1);
    assert!(watch.was_undone(), "redo does not clear an undo notification");
    // a new mutation clears redo
    let (_, _) = h.apply(&r1, Diff::SetRenderPass { pass: RenderPassMode::PbrLit }).unwrap();
    assert!(!h.can_redo());
    let (restored, _) = h.apply(&AppState::default(), Diff::RestoreCheckpoint { snapshot: Box::new(s2.clone()) }).unwrap();
    assert_eq!(restored, s2);
}

#[test]
fn errors_serialize() {
    let v = serde_json::to_value(ReconcileError::UnknownPlacement("p".into())).unwrap();
    assert_eq!(v, serde_json::json!({ "error": "unknownPlacement", "detail": "p" }));
    assert!(serde_json::to_value(ReconcileError::NoActiveScene).is_ok());
}

#[test]
fn diff_json_is_tagged() {
    let d: Diff = serde_json::from_str(r#"{"op":"setRenderPass","pass":"mask"}"#).unwrap();
    assert_eq!(d, Diff::SetRenderPass { pass: RenderPassMode::SemanticMask });
}

#[test]
fn pressure_ladder() {
    let snap = |avail: u64, some: f32, full: f32| ResourceSnapshot {
        ram_total_mb: 1000,
        ram_available_mb: avail,
        psi_memory_some_avg10: some,
        psi_memory_full_avg10: full,
        ..Default::default()
    };
    assert_eq!(snap(500, 0.0, 0.0).classify(), PressureLevel::Normal);
    assert_eq!(snap(200, 0.0, 0.0).classify(), PressureLevel::Soft);
    assert_eq!(snap(500, 12.0, 0.0).classify(), PressureLevel::Soft);
    assert_eq!(snap(100, 0.0, 0.0).classify(), PressureLevel::Hard);
    assert_eq!(snap(500, 0.0, 6.0).classify(), PressureLevel::Hard);
    assert_eq!(snap(40, 0.0, 0.0).classify(), PressureLevel::Emergency);
    assert_eq!(snap(500, 0.0, 25.0).classify(), PressureLevel::Emergency);
    let vram = ResourceSnapshot { vram_used_mb: Some(96), vram_total_mb: Some(100), ..Default::default() };
    assert_eq!(vram.classify(), PressureLevel::Emergency);
}

#[test]
fn policy_gate() {
    let s = loaded();
    let add = Diff::AddPlacement { scene_id: "classroom_demo".into(), placement: placement("pl_new", "CHAR-STUDENT-A") };
    let cam = Diff::SetActiveCamera { camera: CameraDef::default() };
    let unknown = ResourceSnapshot::default();
    assert!(ResourcePolicy::can_accept_diff(&s, &add, &unknown).is_ok());

    let emergency = ResourceSnapshot { pressure_level: PressureLevel::Emergency, ..Default::default() };
    assert_eq!(ResourcePolicy::can_accept_diff(&s, &add, &emergency), Err(ResourceBlockReason::EmergencyFreeze));
    assert!(ResourcePolicy::can_accept_diff(&s, &cam, &emergency).is_ok(), "camera moves never blocked");

    // 840/1000 MB used: a resident asset only adds skinning bytes (fits), a new 200 MB asset does not.
    let tight = ResourceSnapshot { ram_total_mb: 1000, ram_available_mb: 160, ..Default::default() };
    assert!(ResourcePolicy::can_accept_diff(&s, &add, &tight).is_ok());
    let mut big = s.library["CHAR-STUDENT-A"].clone();
    big.id = "BIG".into();
    big.memory_estimate.geometry_bytes = 200 * 1024 * 1024;
    let import = Diff::ImportAsset { asset: big };
    assert!(matches!(ResourcePolicy::can_accept_diff(&s, &import, &tight), Err(ResourceBlockReason::RamHeadroom { .. })));
}

#[test]
fn bone_map_accepts_plain_names_and_signed_entries() {
    use ragatta_core::model::BoneTarget;
    let m: std::collections::BTreeMap<String, BoneTarget> =
        serde_json::from_value(serde_json::json!({ "a": "node_a", "b": { "node": "node_b", "sign": [-1, -1, 1] } })).unwrap();
    assert_eq!((m["a"].node(), m["a"].apply([1.0, 2.0, 3.0])), ("node_a", [1.0, 2.0, 3.0]));
    assert_eq!((m["b"].node(), m["b"].apply([1.0, 2.0, 3.0])), ("node_b", [-1.0, -2.0, 3.0]));
}

#[test]
fn bad_colour_overrides_are_rejected_at_reconcile_time() {
    let s = loaded();
    let sid = s.active_scene_id.clone().unwrap();
    let (s, _) = reconcile(&s, Diff::AddPlacement { scene_id: sid.clone(), placement: placement("pl_x", "CHAR-STUDENT-A") }).unwrap();
    let set = |value: &str| Diff::SetMaterialOverride { scene_id: sid.clone(), placement_id: "pl_x".into(), slot: "Skin".into(), value: value.into() };
    for good in ["#fff", "#A0B1C2", "#a0b1c2ff", "textures/wood.png"] {
        assert!(reconcile(&s, set(good)).is_ok(), "{good}");
    }
    for bad in ["#", "#ggg", "#12345", "#zzzzzz"] {
        assert!(matches!(reconcile(&s, set(bad)), Err(ReconcileError::Invalid(_))), "{bad}");
    }
    let mut p = placement("pl_y", "CHAR-STUDENT-A");
    p.material_overrides.insert("Skin".into(), "#nope".into());
    assert!(matches!(reconcile(&s, Diff::AddPlacement { scene_id: sid, placement: p }), Err(ReconcileError::Invalid(_))));
}

#[test]
fn rigging_validation_rejects_bad_axes_and_colliding_nodes() {
    let asset = |map: serde_json::Value, bones: &[&str]| -> AssetDef {
        let overrides: serde_json::Map<String, serde_json::Value> = bones.iter().map(|b| (b.to_string(), serde_json::json!([1, 0, 0]))).collect();
        serde_json::from_value(serde_json::json!({ "id": "a", "name": "a", "sourceUri": "x.glb", "boneMap": map,
            "poses": { "p": { "id": "p", "label": "p", "boneOverrides": overrides } } }))
        .unwrap()
    };
    let ok = asset(serde_json::json!({ "a": { "node": "n1", "axes": [1, 2, 0] }, "b": "n2" }), &["a", "b"]);
    assert!(ok.validate_rigging().is_ok());
    for (bad, what) in [
        (asset(serde_json::json!({ "a": { "node": "n1", "axes": [0, 0, 2] } }), &["a"]), "axes"),
        (asset(serde_json::json!({ "a": { "node": "n1", "axes": [0, 1, 3] } }), &["a"]), "axes"),
        (asset(serde_json::json!({ "a": { "node": "n1", "sign": [1, 0.5, 1] } }), &["a"]), "sign"),
        (asset(serde_json::json!({ "a": { "node": "n1", "sign": [2, 1, 1] } }), &["a"]), "sign"),
        (asset(serde_json::json!({ "a": "n1", "b": "n1" }), &[]), "both drive node"),
        (asset(serde_json::json!({ "a": "n1" }), &["a", "n1"]), "resolve to the same node"),
    ] {
        let e = bad.validate_rigging().unwrap_err();
        assert!(e.contains(what), "{e}");
        assert!(matches!(reconcile(&AppState::default(), Diff::ImportAsset { asset: bad }), Err(ReconcileError::Invalid(_))));
    }
}

#[test]
fn scene_manifests_with_a_bad_colour_override_are_rejected() {
    let mut scene: SceneDoc = load_scene_file(&root().join("docs/schemas/scene-manifest.example.json")).unwrap();
    scene.placements.get_mut("pl_observer").unwrap().material_overrides.insert("Skin".into(), "#nothex".into());
    assert!(matches!(reconcile(&loaded(), Diff::LoadScene { scene }), Err(ReconcileError::Invalid(_))));
}

/// Example scene with CUT-02's end anchor moved, so the interpolation has something to do.
fn moving_cut() -> (AppState, CutId) {
    let s = loaded();
    let mut scene = s.active_scene().unwrap().clone();
    let cut = scene.cuts.iter_mut().find(|c| c.id == "CUT-02").unwrap();
    cut.duration_frames = 5;
    cut.start.camera.pos = [0.0, 1.0, 4.0];
    cut.end.camera.pos = [4.0, 3.0, 0.0];
    cut.end.camera.focal_length_mm = 85.0;
    cut.start.camera.focal_length_mm = 35.0;
    cut.start.placements.insert(
        "pl_subject".into(),
        PlacementOverride { visible: Some(true), transform: Some(Transform3D { pos: [0.0, 0.0, 0.0], rot: [0.0; 3], scale: [1.0; 3] }), ..Default::default() },
    );
    cut.end.placements.insert(
        "pl_subject".into(),
        PlacementOverride {
            visible: Some(false),
            transform: Some(Transform3D { pos: [2.0, 0.0, -4.0], rot: [0.0, 1.0, 0.0], scale: [1.0; 3] }),
            ..Default::default()
        },
    );
    (reconcile(&s, Diff::LoadScene { scene }).unwrap().0, "CUT-02".into())
}

#[test]
fn state_at_hits_both_anchors_exactly() {
    let (s, cut) = moving_cut();
    for (frame, anchor) in [(0, CutAnchorMode::Start), (4, CutAnchorMode::End)] {
        let at = state_at(&s, &cut, frame).unwrap();
        let (sw, _) = reconcile(&s, Diff::SwitchCut { cut_id: cut.clone(), anchor, hard_cut: true }).unwrap();
        assert_eq!(at.active_camera, sw.active_camera, "frame {frame} camera");
        assert_eq!(at.effective_placements(), sw.effective_placements(), "frame {frame} placements");
    }
}

#[test]
fn state_at_interpolates_linearly_and_switches_discrete_values_at_the_midpoint() {
    let (s, cut) = moving_cut();
    let mid = state_at(&s, &cut, 2).unwrap();
    assert_eq!(mid.active_camera.pos, [2.0, 2.0, 2.0]);
    assert_eq!(mid.active_camera.focal_length_mm, 60.0);
    let subject =
        |st: &AppState, f: u32| st.effective_placements().into_iter().find(|p| p.id == "pl_subject").map(|p| (p.transform.pos, p.visible, f)).unwrap();
    assert_eq!(subject(&mid, 2).0, [1.0, 0.0, -2.0]);
    let (_, vis_before, _) = subject(&state_at(&s, &cut, 1).unwrap(), 1);
    let (_, vis_at_mid, _) = subject(&mid, 2);
    assert!(vis_before && !vis_at_mid, "visibility flips at t = 0.5");
}

#[test]
fn state_at_is_pure_and_validates_its_input() {
    let (s, cut) = moving_cut();
    let before = s.clone();
    state_at(&s, &cut, 3).unwrap();
    assert_eq!(s, before, "the input state must not change");
    assert!(state_at(&s, &cut, 3).unwrap().active_cut_id.is_none());
    assert!(matches!(state_at(&s, &cut, 5), Err(ReconcileError::Invalid(_))), "frame == durationFrames is out of range");
    assert!(matches!(state_at(&s, "NOPE", 0), Err(ReconcileError::UnknownCut(_))));
    assert!(matches!(state_at(&AppState::default(), &cut, 0), Err(ReconcileError::NoActiveScene)));
}

#[test]
fn a_one_frame_cut_is_its_start_anchor() {
    let (s, cut) = moving_cut();
    let mut scene = s.active_scene().unwrap().clone();
    scene.cuts.iter_mut().find(|c| c.id == cut).unwrap().duration_frames = 1;
    let s = reconcile(&s, Diff::LoadScene { scene }).unwrap().0;
    assert_eq!(state_at(&s, &cut, 0).unwrap().active_camera.pos, [0.0, 1.0, 4.0]);
    assert!(state_at(&s, &cut, 1).is_err());
}

#[test]
fn state_at_plays_baked_clips_through_the_cut_and_leaves_other_placements_alone() {
    let (s, cut) = moving_cut();
    let walker: AssetDef = serde_json::from_value(serde_json::json!({ "id": "WALKER", "name": "w", "sourceUri": "x.glb", "clips": ["walk"] })).unwrap();
    let s = reconcile(&s, Diff::ImportAsset { asset: walker }).unwrap().0;
    let mut scene = s.active_scene().unwrap().clone();
    scene.fps = 24;
    scene.cuts.iter_mut().find(|c| c.id == cut).unwrap().duration_frames = 25;
    let mk = |id: &str, asset: &str, pose: Option<&str>, t: Option<f32>| -> Placement {
        let mut p = placement(id, asset);
        p.pose_or_anim = pose.map(Into::into);
        p.anim_time_sec = t;
        p
    };
    scene.placements.insert("clip".into(), mk("clip", "WALKER", Some("walk"), Some(1.0)));
    scene.placements.insert("table".into(), mk("table", "CHAR-STUDENT-A", Some("seated_sketching"), Some(1.0)));
    scene.placements.insert("none".into(), mk("none", "WALKER", None, None));
    let s = reconcile(&s, Diff::LoadScene { scene }).unwrap().0;
    let at = |frame: u32| state_at(&s, &cut, frame).unwrap().effective_placements();
    let time = |ps: &[Placement], id: &str| ps.iter().find(|p| p.id == id).unwrap().anim_time_sec;
    assert_eq!(time(&at(0), "clip"), Some(1.0), "frame 0 keeps the requested time");
    assert_eq!(time(&at(12), "clip"), Some(1.5), "12 frames at 24 fps = 0.5 s later");
    assert_eq!(time(&at(12), "table"), Some(1.0), "a joint-table pose is a still: its time does not advance");
    assert_eq!(time(&at(12), "none"), None, "no pose, no clip time");
}

#[test]
fn cut_anchor_animation_samples_interpolate_and_fall_back_without_leaking_between_cuts() {
    let base = loaded();
    let walker: AssetDef = serde_json::from_value(serde_json::json!({
        "id": "WALKER",
        "name": "walker",
        "sourceUri": "walker.glb",
        "clips": ["walk"]
    }))
    .unwrap();
    let base = reconcile(&base, Diff::ImportAsset { asset: walker }).unwrap().0;
    let mut manifest = serde_json::to_value(base.active_scene().unwrap()).unwrap();
    manifest["placements"]["pl_subject"]["assetId"] = serde_json::json!("WALKER");
    manifest["placements"]["pl_subject"]["poseOrAnim"] = serde_json::json!("walk");
    manifest["placements"]["pl_subject"]["animTimeSec"] = serde_json::json!(0.3);
    manifest["cuts"][0]["durationFrames"] = serde_json::json!(5);
    manifest["cuts"][1]["durationFrames"] = serde_json::json!(5);
    manifest["cuts"][0]["start"]["placements"]["pl_subject"]["animTimeSec"] = serde_json::json!(0.2);
    manifest["cuts"][0]["end"]["placements"]["pl_subject"]["animTimeSec"] = serde_json::json!(0.6);
    // CUT-02 has only a start sample; its end time must fall back to the base placement time.
    manifest["cuts"][1]["start"]["placements"]["pl_subject"]["animTimeSec"] = serde_json::json!(0.1);
    let scene: SceneDoc = serde_json::from_value(manifest).unwrap();
    let state = reconcile(&base, Diff::LoadScene { scene }).unwrap().0;

    let time_at = |cut: &str, frame: u32| state_at(&state, cut, frame).unwrap().active_scene().unwrap().placements["pl_subject"].anim_time_sec.unwrap();
    assert!((time_at("CUT-01", 0) - 0.2).abs() < 1e-6);
    assert!((time_at("CUT-01", 2) - 0.4).abs() < 1e-6);
    assert!((time_at("CUT-01", 4) - 0.6).abs() < 1e-6);
    assert!((time_at("CUT-02", 0) - 0.1).abs() < 1e-6);
    assert!((time_at("CUT-02", 4) - 0.3).abs() < 1e-6, "the missing end sample uses the base time");
    assert_eq!(state.active_scene().unwrap().placements["pl_subject"].anim_time_sec, Some(0.3));
    for (anchor, expected) in [(CutAnchorMode::Start, 0.2), (CutAnchorMode::End, 0.6)] {
        let (selected, _) = reconcile(&state, Diff::SwitchCut { cut_id: "CUT-01".into(), anchor, hard_cut: true }).unwrap();
        let effective = selected.effective_placements().into_iter().find(|p| p.id == "pl_subject").unwrap();
        assert!((effective.anim_time_sec.unwrap() - expected).abs() < 1e-6);
    }
}

#[test]
fn anchor_samples_on_non_playing_selections_are_ignored_and_far_samples_stay_finite() {
    let base = loaded();
    let walker: AssetDef = serde_json::from_value(serde_json::json!({ "id": "WALKER", "name": "walker", "sourceUri": "walker.glb", "clips": ["walk"],
        "poses": { "frozen": { "id": "frozen", "label": "Frozen", "sourceClip": "walk", "sampleTimeSec": 0.5 } } }))
    .unwrap();
    let base = reconcile(&base, Diff::ImportAsset { asset: walker }).unwrap().0;
    let mut manifest = serde_json::to_value(base.active_scene().unwrap()).unwrap();
    manifest["placements"]["pl_subject"]["assetId"] = serde_json::json!("WALKER");
    manifest["placements"]["pl_subject"]["poseOrAnim"] = serde_json::json!("walk");
    manifest["placements"]["pl_subject"]["animTimeSec"] = serde_json::json!(0.3);
    manifest["cuts"][0]["durationFrames"] = serde_json::json!(5);
    // The start anchor freezes the pose, so its sample is ignored and the start falls back to the base time.
    manifest["cuts"][0]["start"]["placements"]["pl_subject"] = serde_json::json!({ "poseOrAnim": "frozen", "animTimeSec": 0.9 });
    manifest["cuts"][0]["end"]["placements"]["pl_subject"] = serde_json::json!({ "animTimeSec": 0.5 });
    manifest["cuts"][1]["durationFrames"] = serde_json::json!(3);
    manifest["cuts"][1]["start"]["placements"]["pl_subject"] = serde_json::json!({ "animTimeSec": -3.0e38 });
    manifest["cuts"][1]["end"]["placements"]["pl_subject"] = serde_json::json!({ "animTimeSec": 3.0e38 });
    let scene: SceneDoc = serde_json::from_value(manifest).unwrap();
    let state = reconcile(&base, Diff::LoadScene { scene }).unwrap().0;
    let time_at = |cut: &str, frame: u32| state_at(&state, cut, frame).unwrap().active_scene().unwrap().placements["pl_subject"].anim_time_sec.unwrap();
    assert!((time_at("CUT-01", 4) - 0.5).abs() < 1e-6);
    assert!((time_at("CUT-01", 2) - 0.4).abs() < 1e-6, "interpolates from the base 0.3, not the ignored 0.9");
    assert!((0..3).all(|f| time_at("CUT-02", f).is_finite()), "far-apart finite samples do not overflow");
    assert_eq!(time_at("CUT-02", 1), 0.0);
}

#[test]
fn batch_is_all_or_nothing_and_one_undo_step() {
    let s = loaded();
    let sid = "classroom_demo".to_string();
    let add = |id: &str| Diff::AddPlacement { scene_id: sid.clone(), placement: placement(id, "CHAR-STUDENT-A") };
    let mut h = History::default();
    let (s1, fx) = h.apply(&s, Diff::Batch { diffs: vec![add("pl_a"), add("pl_b")] }).unwrap();
    assert_eq!(fx.len(), 4);
    assert!(s1.scenes[&sid].placements.contains_key("pl_a") && s1.scenes[&sid].placements.contains_key("pl_b"));
    // One undo step undoes both.
    assert_eq!(h.apply(&s1, Diff::Undo).unwrap().0, s);
    // A failing member rejects the whole batch and records no history.
    let mut h = History::default();
    let bad = Diff::Batch { diffs: vec![add("pl_a"), add("pl_a")] };
    assert_eq!(h.apply(&s, bad).unwrap_err(), ReconcileError::DuplicatePlacement("pl_a".into()));
    assert!(!h.can_undo());
    assert!(reconcile(&s, Diff::Batch { diffs: vec![] }).is_err());
    assert_eq!(reconcile(&s, Diff::Batch { diffs: vec![Diff::Undo] }).unwrap_err(), ReconcileError::NotReconcilable);
}

/// T-051: a pose on a clip keeps playing through a cut unless `sampleTimeSec` freezes it; `sourceClip` must name a clip.
#[test]
fn a_pose_on_a_clip_plays_through_a_cut_unless_sampled() {
    let mut s = AppState::default();
    for mut a in load_library_file(&root().join("assets/test/test-library.json")).unwrap() {
        if a.id == "TEST-CESIUMMAN" {
            for (id, at) in [("play", None), ("frozen", Some(0.5))] {
                a.poses.insert(
                    id.into(),
                    serde_json::from_value(serde_json::json!({ "id": id, "label": id, "sourceClip": "clip0", "sampleTimeSec": at })).unwrap(),
                );
            }
            let mut inf = a.poses["play"].clone();
            inf.root_offset = [f32::INFINITY, 0.0, 0.0];
            assert!(reconcile(&s, Diff::ImportAsset { asset: a.clone() }).is_ok());
            let imported = reconcile(&s, Diff::ImportAsset { asset: a.clone() }).unwrap().0;
            assert!(reconcile(&imported, Diff::UpsertPose { asset_id: a.id.clone(), pose: inf }).is_err(), "non-finite pose value");
            let mut bad = a.clone();
            bad.poses.get_mut("play").unwrap().source_clip = Some("nope".into());
            assert!(reconcile(&s, Diff::ImportAsset { asset: bad }).is_err(), "sourceClip outside `clips`");
        }
        s = reconcile(&s, Diff::ImportAsset { asset: a }).unwrap().0;
    }
    let mut scene = load_scene_file(&root().join("assets/test/scene.json")).unwrap();
    scene.cuts[0].duration_frames = 25;
    let (cut, fps) = (scene.cuts[0].id.clone(), scene.fps as f32);
    let s = reconcile(&s, Diff::LoadScene { scene }).unwrap().0;
    let time_of = |pose: &str| {
        let mut s = s.clone();
        let id = s.active_scene_id.clone().unwrap();
        s.scenes.get_mut(&id).unwrap().placements.get_mut("pl_man").unwrap().pose_or_anim = Some(pose.into());
        state_at(&s, &cut, 12).unwrap().active_scene().unwrap().placements["pl_man"].anim_time_sec
    };
    assert_eq!(time_of("play"), Some(12.0 / fps));
    assert_eq!(time_of("frozen"), None, "a sampled pose does not advance");
}

/// T-050: several library files combine in order; an id defined by two of them is an error naming both.
#[test]
fn libraries_combine_and_a_duplicate_id_is_an_error() {
    let dir = std::env::temp_dir().join(format!("ragatta-libs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, ids: &[&str]| {
        let assets: Vec<_> = ids.iter().map(|id| serde_json::json!({ "id": id, "name": id, "sourceUri": "builtin:box" })).collect();
        let p = dir.join(name);
        std::fs::write(&p, serde_json::to_string(&assets).unwrap()).unwrap();
        p
    };
    let (a, b, c) = (write("a.json", &["X", "Y"]), write("b.json", &["Z"]), write("c.json", &["Y"]));
    let ids = |ps: &[std::path::PathBuf]| load_libraries(ps).map(|v| v.into_iter().map(|a| a.id).collect::<Vec<_>>());
    assert_eq!(ids(&[a.clone(), b.clone()]).unwrap(), ["X", "Y", "Z"]);
    let err = ids(&[a.clone(), c.clone()]).unwrap_err().to_string();
    assert!(err.contains("`Y`") && err.contains("a.json") && err.contains("c.json"), "{err}");
    assert!(ids(&[a, b, c]).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

/// T-048 gate: every committed manifest still loads with strict keys.
#[test]
fn every_committed_manifest_loads_with_strict_keys() {
    for lib in ["assets/library.json", "assets/test/test-library.json"] {
        load_library_file(&root().join(lib)).unwrap_or_else(|e| panic!("{lib}: {e}"));
    }
    for scene in ["assets/test/scene.json", "docs/schemas/scene-manifest.example.json", "spikes/s011-matrix-stress/lineup.json"] {
        load_scene_file(&root().join(scene)).unwrap_or_else(|e| panic!("{scene}: {e}"));
    }
}

/// T-048: a misspelt key is an error naming it, at every level of a scene and of a library entry; `$comment` is the exception.
#[test]
fn unknown_keys_are_rejected_but_comment_is_allowed() {
    let scene: serde_json::Value = serde_json::from_slice(&std::fs::read(root().join("assets/test/scene.json")).unwrap()).unwrap();
    assert!(scene.get("$comment").is_some(), "the fixture carries a $comment");
    let with = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut v = scene.clone();
        edit(&mut v);
        serde_json::from_value::<SceneDoc>(v).map_err(|e| e.to_string())
    };
    assert!(with(&|_| {}).is_ok());
    for (what, edit) in [
        ("top", (&|v: &mut serde_json::Value| v["rendrPass"] = "cel".into()) as &dyn Fn(&mut serde_json::Value)),
        ("placement", &|v| v["placements"]["pl_man"]["visibel"] = true.into()),
        ("transform", &|v| v["placements"]["pl_man"]["transform"]["position"] = serde_json::json!([0, 0, 0])),
    ] {
        let err = with(edit).expect_err(what);
        assert!(err.contains("unknown field"), "{what}: {err}");
    }
    let asset = |extra: serde_json::Value| {
        let mut a = serde_json::json!({ "id": "A", "name": "A", "sourceUri": "builtin:box" });
        a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value::<AssetDef>(a)
    };
    assert!(asset(serde_json::json!({ "$comment": "note" })).is_ok());
    assert!(asset(serde_json::json!({ "unitscale": 2 })).unwrap_err().to_string().contains("unitscale"));
}

/// T-053: a per-cut override is set, replaced and cleared through `SetCutOverride`; bad input is rejected; it undoes.
#[test]
fn set_cut_override_sets_clears_and_undoes() {
    let (s, cut) = moving_cut();
    let at = |s: &AppState, anchor: CutAnchorMode| {
        let c = s.active_scene().unwrap().cuts.iter().find(|c| c.id == cut).unwrap().clone();
        (if anchor == CutAnchorMode::Start { c.start } else { c.end }).placements.get("pl_subject").cloned()
    };
    let set =
        |ovr: Option<PlacementOverride>, anchor, placement: &str| Diff::SetCutOverride { cut_id: cut.clone(), anchor, placement_id: placement.into(), ovr };
    let hidden = PlacementOverride { visible: Some(false), ..Default::default() };

    let mut h = History::default();
    let (s1, fx) = h.apply(&s, set(Some(hidden.clone()), CutAnchorMode::Start, "pl_subject")).unwrap();
    assert_eq!(at(&s1, CutAnchorMode::Start), Some(hidden), "the entry is replaced, not merged");
    assert_eq!(at(&s1, CutAnchorMode::End), at(&s, CutAnchorMode::End), "the other anchor is untouched");
    assert!(fx.contains(&SideEffect::RebuildProjection));

    let (s2, _) = h.apply(&s1, set(None, CutAnchorMode::Start, "pl_subject")).unwrap();
    assert_eq!(at(&s2, CutAnchorMode::Start), None, "None clears the entry");
    assert!(reconcile(&s2, set(None, CutAnchorMode::Start, "pl_subject")).is_ok(), "clearing nothing is fine");

    assert!(matches!(reconcile(&s, set(Some(PlacementOverride::default()), CutAnchorMode::End, "pl_ghost")), Err(ReconcileError::UnknownPlacement(_))));
    let nan = PlacementOverride { transform: Some(Transform3D { pos: [f32::NAN, 0.0, 0.0], rot: [0.0; 3], scale: [1.0; 3] }), ..Default::default() };
    assert!(reconcile(&s, set(Some(nan), CutAnchorMode::End, "pl_subject")).is_err());
    let nan_time = PlacementOverride { anim_time_sec: Some(f32::NAN), ..Default::default() };
    assert!(reconcile(&s, set(Some(nan_time), CutAnchorMode::End, "pl_subject")).is_err());
    let bad_cut = Diff::SetCutOverride { cut_id: "NOPE".into(), anchor: CutAnchorMode::Start, placement_id: "pl_subject".into(), ovr: None };
    assert!(matches!(reconcile(&s, bad_cut), Err(ReconcileError::UnknownCut(_))));

    // A stale override of a removed placement can still be cleared; setting one cannot.
    let (gone, _) = reconcile(&s1, Diff::RemovePlacement { scene_id: s1.active_scene_id.clone().unwrap(), placement_id: "pl_subject".into() }).unwrap();
    assert_eq!(at(&reconcile(&gone, set(None, CutAnchorMode::Start, "pl_subject")).unwrap().0, CutAnchorMode::Start), None, "the stale entry is removed");
    assert!(reconcile(&gone, set(Some(PlacementOverride::default()), CutAnchorMode::Start, "pl_subject")).is_err());

    let (undone, _) = h.apply(&s2, Diff::Undo).unwrap();
    assert_eq!(at(&undone, CutAnchorMode::Start), at(&s1, CutAnchorMode::Start));
}

/// T-089: morph target weights validate, stay omitted on the wire when empty, override at cut anchors, and interpolate across cuts.
#[test]
fn morph_weights_validate_override_and_interpolate_across_cuts() {
    let (s, cut) = moving_cut();
    let sid = s.active_scene_id.clone().unwrap();
    let base_json = serde_json::to_value(&s.scenes[&sid].placements["pl_subject"]).unwrap();
    assert!(base_json.get("morphWeights").is_none(), "empty morphWeights stays omitted on the wire");

    // Reject empty target names and non-finite weights.
    let bad_name = Diff::SetMorphWeights { scene_id: sid.clone(), placement_id: "pl_subject".into(), weights: [(" ".into(), 0.5)].into() };
    assert!(matches!(reconcile(&s, bad_name), Err(ReconcileError::Invalid(_))));
    let bad_val = Diff::SetMorphWeights { scene_id: sid.clone(), placement_id: "pl_subject".into(), weights: [("fullness".into(), f32::NAN)].into() };
    assert!(matches!(reconcile(&s, bad_val), Err(ReconcileError::Invalid(_))));

    let (s1, fx) = reconcile(
        &s,
        Diff::SetMorphWeights { scene_id: sid.clone(), placement_id: "pl_subject".into(), weights: [("fullness".into(), 0.2), ("smile".into(), 1.0)].into() },
    )
    .unwrap();
    assert_eq!(fx, vec![SideEffect::SyncPlacement { placement_id: "pl_subject".into() }]);
    assert_eq!(s1.scenes[&sid].placements["pl_subject"].morph_weights["fullness"], 0.2);

    // Override at the end anchor: fullness ramps 0.2 -> 0.8 and smile fades 1.0 -> 0.0 (absent from end override).
    let ovr = PlacementOverride { morph_weights: Some([("fullness".into(), 0.8)].into()), ..Default::default() };
    let (s2, _) =
        reconcile(&s1, Diff::SetCutOverride { cut_id: cut.clone(), anchor: CutAnchorMode::End, placement_id: "pl_subject".into(), ovr: Some(ovr) }).unwrap();

    // Active cut at Start uses base (0.2, 1.0); at End uses override (0.8 only).
    let (at_end, _) = reconcile(&s2, Diff::SwitchCut { cut_id: cut.clone(), anchor: CutAnchorMode::End, hard_cut: true }).unwrap();
    let eff = at_end.effective_placements();
    let sub = eff.iter().find(|p| p.id == "pl_subject").unwrap();
    assert_eq!(sub.morph_weights, [("fullness".into(), 0.8)].into());

    // `moving_cut` has durationFrames = 5 (frames 0..=4), so frame 2 is exact midpoint t = 0.5.
    let mid = state_at(&s2, &cut, 2).unwrap();
    let mw = &mid.scenes[&sid].placements["pl_subject"].morph_weights;
    assert!((mw["fullness"] - 0.5).abs() < 1e-6, "{mw:?}");
    assert!((mw["smile"] - 0.5).abs() < 1e-6, "{mw:?}");
}
