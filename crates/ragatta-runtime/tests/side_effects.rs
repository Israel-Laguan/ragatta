use ragatta_core::{AppState, Diff, RenderPassMode, SideEffect, reconcile};
use ragatta_runtime::{bevy::prelude::*, live::*};
use serde_json::json;

fn world() -> World {
    let mut w = World::new();
    w.init_resource::<Assets<Mesh>>();
    w.init_resource::<Assets<StandardMaterial>>();
    w
}

fn snapshot(w: &mut World) -> Vec<String> {
    assert!(apply_ready_gltfs(w).unwrap());
    let mut out = vec![];
    for (p, t, v, children) in w.query::<(&Placed, &Transform, &Visibility, &Children)>().iter(w) {
        let colors: Vec<_> = children
            .iter()
            .map(|e| {
                let h = w.get::<MeshMaterial3d<StandardMaterial>>(e).unwrap();
                w.resource::<Assets<StandardMaterial>>().get(&h.0).unwrap().base_color
            })
            .collect();
        out.push(format!("{} {t:?} {v:?} {colors:?}", p.id));
    }
    for (t, l) in w.query::<(&Transform, &DirectionalLight)>().iter(w) {
        out.push(format!("{t:?} {} {:?}", l.illuminance, l.color));
    }
    out.sort();
    out
}

#[test]
fn incremental_matches_fresh_projection_after_each_edit() {
    let mut state = AppState::default();
    for (id, uri) in [("box", "builtin:box"), ("sprite", "builtin:sprite")] {
        let asset = serde_json::from_value(json!({"id":id,"name":id,"sourceUri":uri})).unwrap();
        state = reconcile(&state, Diff::ImportAsset { asset }).unwrap().0;
    }
    let scene = serde_json::from_value(json!({"schemaVersion":1,"id":"s","name":"s",
        "lights":{"key":{"id":"key","kind":"directional","colorHex":"#ffffff","intensity":1,"pos":[1,2,3]}},
        "groups":{"g":{"id":"g","transform":{"pos":[1,0,0],"rot":[0,0,0],"scale":[2,2,2]}}},
        "placements":{
        "a":{"id":"a","assetId":"box","group":"g"},"b":{"id":"b","assetId":"box"},"c":{"id":"c","assetId":"sprite"}
    }}))
    .unwrap();
    state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
    let mut w = world();
    let mut cache = Resident::default();
    project(&mut w, &mut cache, &state).unwrap();
    let mut camera = state.active_camera.clone();
    camera.pos[0] += 3.;
    let mut placement = state.active_scene().unwrap().placements["a"].clone();
    placement.transform.pos[1] += 2.;
    let mut asset = state.library["box"].clone();
    asset.material_slots.insert("color".into(), "#00ff00".into());
    let stable = |w: &mut World| w.query::<(Entity, &Placed)>().iter(w).find(|(_, p)| p.id == "b").unwrap().0;
    for diff in [
        Diff::SetActiveCamera { camera },
        Diff::SetRenderPass { pass: RenderPassMode::Depth },
        Diff::UpsertPlacement { scene_id: "s".into(), placement: placement.clone() },
        Diff::SetVisible { scene_id: "s".into(), placement_id: "a".into(), visible: false },
        Diff::RemovePlacement { scene_id: "s".into(), placement_id: "a".into() },
        Diff::AddPlacement { scene_id: "s".into(), placement },
        Diff::Batch {
            diffs: vec![
                Diff::RemovePlacement { scene_id: "s".into(), placement_id: "a".into() },
                Diff::AddPlacement { scene_id: "s".into(), placement: state.active_scene().unwrap().placements["a"].clone() },
            ],
        },
        Diff::ImportAsset { asset },
        Diff::RestoreCheckpoint { snapshot: Box::new(state.clone()) },
    ] {
        let before = stable(&mut w);
        let (next, fx) = reconcile(&state, diff.clone()).unwrap();
        state = next;
        apply_effects(&mut w, &mut cache, &state, &[fx.clone(), fx.clone()].concat()).unwrap();
        let mut fresh = world();
        project(&mut fresh, &mut Resident::default(), &state).unwrap();
        assert_eq!(snapshot(&mut w), snapshot(&mut fresh), "{diff:?}");
        if !fx.contains(&SideEffect::RebuildProjection) && !matches!(diff, Diff::ImportAsset { .. }) {
            assert_eq!(stable(&mut w), before);
        }
    }
}
