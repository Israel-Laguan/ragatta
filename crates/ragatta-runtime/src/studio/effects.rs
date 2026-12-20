//! Incremental live PBR projection. Resolve a burst against its final effective placements.
use super::*;
use ragatta_core::{AssetDef, SideEffect};
use std::collections::HashSet;

#[derive(Resource)]
pub(super) struct Library(pub BTreeMap<String, AssetDef>);
#[derive(Resource)]
pub(super) struct RigSubset(pub HashSet<String>);

fn links(p: &Placement) -> impl Iterator<Item = &str> {
    p.sockets.iter().map(|s| s.placement_id.as_str()).chain(
        p.look_at
            .iter()
            .map(|l| &l.target)
            .chain(p.aim_at.iter().map(|a| &a.target))
            .chain(p.contacts.iter().map(|c| &c.target))
            .filter_map(|t| t.bone().map(|(id, _)| id)),
    )
}

fn constrained(p: &Placement) -> bool {
    !p.sockets.is_empty() || p.look_at.is_some() || p.aim_at.is_some() || !p.contacts.is_empty()
}

/// Returns whether the caller should poll asset readiness. The live camera belongs to the app.
/// Capture pass changes have no effect on the PBR viewport.
pub fn apply_effects(world: &mut World, resident: &mut Resident, state: &AppState, effects: &[SideEffect]) -> Result<bool, RuntimeError> {
    if effects.contains(&SideEffect::RebuildProjection) || !world.contains_resource::<Library>() {
        project(world, resident, state)?;
        return Ok(true);
    }
    let mut camera = false;
    let mut ids = HashSet::new();
    let mut assets = HashSet::new();
    for effect in effects {
        match effect {
            SideEffect::SyncPlacement { placement_id } | SideEffect::DespawnPlacement { placement_id } => {
                ids.insert(placement_id.clone());
            }
            SideEffect::LoadAsset { asset_id } => {
                if world.resource::<Library>().0.get(asset_id) != state.library.get(asset_id) {
                    assets.insert(asset_id);
                }
            }
            SideEffect::SyncCamera if !camera => {
                camera = true;
                face_sprites(world, &state.active_camera);
                for mut t in world.query_filtered::<&mut Transform, With<particles::Quad>>().iter_mut(world) {
                    let pos = t.translation;
                    t.look_at(pos + (pos - Vec3::from(state.active_camera.pos)), Vec3::Y);
                }
            }
            SideEffect::SyncCamera | SideEffect::SyncRenderPass | SideEffect::RebuildProjection => {}
        }
    }
    if ids.is_empty() && assets.is_empty() {
        return Ok(false);
    }
    let all = state.effective_placements();
    let shown: Vec<_> = all.iter().map(|p| p.visible).collect();
    let needed = if all.iter().any(constrained) { rig_closure(&all, &shown) } else { shown };
    let mut query = world.query::<(Entity, &Placed)>();
    let old: HashMap<_, _> = query.iter(world).map(|(e, p)| (p.id.clone(), (e, &p.placement))).collect();
    let mut changed = HashSet::new();
    for (p, need) in all.iter().zip(&needed) {
        if *need && (assets.contains(&p.asset_id) || (ids.contains(&p.id) && old.get(&p.id).is_none_or(|(_, prev)| *prev != p))) {
            changed.insert(p.id.clone());
        }
    }
    let wanted: HashSet<_> = all.iter().zip(&needed).filter(|(_, n)| **n).map(|(p, _)| &p.id).collect();
    changed.extend(old.keys().filter(|id| !wanted.contains(*id)).cloned());
    // Include both graphs so removing a socket also restores its former child's transform.
    loop {
        let before = changed.len();
        for p in all.iter().chain(old.values().map(|(_, p)| *p)).filter(|p| constrained(p)) {
            for id in links(p) {
                if changed.contains(&p.id) || changed.contains(id) {
                    changed.insert(p.id.clone());
                    changed.insert(id.to_owned());
                }
            }
        }
        if before == changed.len() {
            break;
        }
    }
    let removed: Vec<_> = changed.iter().filter_map(|id| old.get(id).map(|(e, _)| *e)).collect();
    if !assets.is_empty() {
        world.insert_resource(Library(state.library.clone()));
    }
    if changed.is_empty() {
        return Ok(false);
    }
    for e in removed {
        world.entity_mut(e).despawn();
    }
    if all.iter().any(|p| changed.contains(&p.id) && constrained(p)) {
        if !world.contains_resource::<rig::RigPending>() {
            world.insert_resource(rig::RigPending);
            world.insert_resource(RigSubset(changed.clone()));
        } else if let Some(mut pending) = world.get_resource_mut::<RigSubset>() {
            pending.0.extend(changed.iter().cloned());
        }
    }
    for (p, need) in all.iter().zip(needed) {
        if need && changed.contains(&p.id) {
            Studio::spawn_placement(world, resident, state, p, RenderPassMode::PbrLit, !p.visible)?;
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ragatta_core::{Diff, load_library_file, load_scene_file, reconcile};

    #[test]
    fn pending_rig_and_hidden_socket_parent_match_a_rebuild() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test");
        let mut state = AppState::default();
        for asset in load_library_file(&dir.join("test-library.json")).unwrap() {
            state = reconcile(&state, Diff::ImportAsset { asset }).unwrap().0;
        }
        let mut scene = load_scene_file(&dir.join("scene.json")).unwrap();
        let mut parent = scene.placements["pl_fig"].clone();
        parent.visible = false;
        parent.sockets = serde_json::from_value(serde_json::json!([{"joint":"thigh.L","placementId":"pl_man"}])).unwrap();
        scene.placements.insert(parent.id.clone(), parent.clone());
        state = reconcile(&state, Diff::LoadScene { scene }).unwrap().0;
        let mut studio = {
            let _lock = crate::device_lifecycle();
            let Ok(studio) = std::panic::catch_unwind(|| Studio::new(24)) else { return eprintln!("SKIP: no render engine") };
            studio
        };
        let mut cache = Resident::default();
        project(studio.world(), &mut cache, &state).unwrap();
        let settled = |studio: &mut Studio| {
            for _ in 0..MAX_LOAD_FRAMES {
                if apply_ready_gltfs(studio.world()).unwrap() {
                    let w = studio.world();
                    return w.query::<(&Placed, &Transform, &Visibility)>().iter(w).map(|(p, t, v)| (p.id.clone(), (*t, *v))).collect::<BTreeMap<_, _>>();
                }
                studio.update();
            }
            panic!("rig did not settle")
        };
        for detach in [false, true] {
            parent.transform.pos[0] += 1.;
            if detach {
                parent.sockets.clear();
            }
            let diff = Diff::UpsertPlacement { scene_id: state.active_scene_id.clone().unwrap(), placement: parent.clone() };
            let (next, fx) = reconcile(&state, diff).unwrap();
            state = next;
            apply_effects(studio.world(), &mut cache, &state, &fx).unwrap();
            let actual = settled(&mut studio);
            project(studio.world(), &mut cache, &state).unwrap();
            assert_eq!(actual, settled(&mut studio));
            assert_eq!(actual.contains_key("pl_fig"), !detach);
        }
        let _lock = crate::device_lifecycle();
        drop(studio);
    }
}
