use ragatta_core::*;
use std::path::Path;

#[test]
fn storyboard_shares_the_stage_but_isolates_camera_light_and_pose() {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let mut base = AppState::default();
    for asset in load_library_file(&root.join("assets/test/test-library.json")).unwrap() {
        base = reconcile(&base, Diff::ImportAsset { asset }).unwrap().0;
    }
    let scene = load_scene_file(&root.join("docs/schemas/storyboard.example.json")).unwrap();
    let base = reconcile(&base, Diff::LoadScene { scene }).unwrap().0;
    for (cut, lens, intensity, pose, actor_x) in [("close", 55., 1., "seated", 1.5), ("wide", 35., 2., "clip0", 1.)] {
        for frame in [0, 12, 23] {
            let shot = state_at(&base, cut, frame).unwrap();
            assert_eq!(shot.active_camera.focal_length_mm, lens);
            let key = &shot.active_scene().unwrap().lights["key"];
            assert_eq!(key.intensity, if cut == "close" && frame == 12 { 0.5 } else { intensity });
            assert_eq!(key.color_hex, if cut == "close" { "#ffd8b0" } else { "#ffffff" });
            assert_eq!(base.active_scene().unwrap().lights["key"].intensity, 2.0);
            let cast = shot.effective_placements();
            let actor = cast.iter().find(|p| p.id == "actor").unwrap();
            assert_eq!(actor.pose_or_anim.as_deref(), Some(pose));
            assert_eq!(actor.transform.pos[0], actor_x);
            assert_eq!(cast.iter().find(|p| p.id == "partner").unwrap().transform.pos[0], 2.);
        }
    }
}

#[test]
fn sparse_anchor_lights_interpolate_and_inherit_without_creating_lights() {
    let mut scene = load_scene_file(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/schemas/storyboard.example.json"))).unwrap();
    let cut = &mut scene.cuts[0];
    cut.duration_frames = 3;
    cut.end.lights.insert("key".into(), LightOverride { intensity: Some(0.), color_hex: Some("#000".into()) });
    let base = reconcile(&AppState::default(), Diff::LoadScene { scene }).unwrap().0;
    let mid = state_at(&base, "wide", 1).unwrap();
    let light = &mid.active_scene().unwrap().lights["key"];
    assert_eq!((light.intensity, light.color_hex.as_str()), (1., "#808080"));
    let mut cut = base.active_scene().unwrap().cuts[0].clone();
    cut.duration_frames = 1;
    let single = reconcile(&base, Diff::UpsertCut { cut: cut.clone() }).unwrap().0;
    let end = state_at_anchor(&single, "wide", CutAnchorMode::End).unwrap();
    let live = single.active_scene().unwrap().effective_lights(Some(&cut), CutAnchorMode::End);
    assert_eq!(live, end.active_scene().unwrap().lights);
    cut.end.lights.get_mut("key").unwrap().color_hex = Some("bad".into());
    assert!(reconcile(&base, Diff::UpsertCut { cut }).is_err());
    let no_key = reconcile(&base, Diff::RemoveLight { scene_id: "duet".into(), light_id: "key".into() }).unwrap().0;
    assert!(state_at(&no_key, "close", 12).unwrap().active_scene().unwrap().lights.is_empty());
}
