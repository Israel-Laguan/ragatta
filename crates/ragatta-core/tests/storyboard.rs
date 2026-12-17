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
            assert_eq!(shot.active_scene().unwrap().lights["key"].intensity, intensity);
            let cast = shot.effective_placements();
            let actor = cast.iter().find(|p| p.id == "actor").unwrap();
            assert_eq!(actor.pose_or_anim.as_deref(), Some(pose));
            assert_eq!(actor.transform.pos[0], actor_x);
            assert_eq!(cast.iter().find(|p| p.id == "partner").unwrap().transform.pos[0], 2.);
        }
    }
}
