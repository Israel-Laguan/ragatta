//! Typed `Diff`, `SideEffect` and the pure `reconcile()` (docs/architecture.md §3).

use crate::beat::CutBeat;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Diff {
    ImportCharacter {
        character: crate::CharacterDef,
    },
    UpsertCharacter {
        character: crate::CharacterDef,
    },
    SetPlacementCharacter {
        scene_id: SceneId,
        placement_id: PlacementId,
        character_id: Option<crate::CharacterId>,
    },
    // Asset Studio
    ImportAsset {
        asset: AssetDef,
    },
    /// Add or replace a scene-local pose of a library asset in the active scene (the library is never written).
    UpsertPose {
        asset_id: AssetId,
        pose: NamedPose,
    },
    /// Attach or replace a generated canonical `RigProfile` on a library asset (T-091).
    SetRigProfile {
        asset_id: AssetId,
        profile: crate::canonical::RigProfile,
    },
    /// Add or replace a reusable canonical pose in the active scene (T-090/T-092).
    UpsertCanonicalPose {
        pose: crate::canonical::CanonicalPose,
    },
    /// Add or replace a reusable canonical clip in the active scene (T-092).
    UpsertCanonicalClip {
        clip: crate::canonical::CanonicalClip,
    },
    UpsertBoneTag {
        asset_id: AssetId,
        tag: BoneTag,
    },

    // Scene Compositor
    LoadScene {
        scene: SceneDoc,
    },
    AddPlacement {
        scene_id: SceneId,
        placement: Placement,
    },
    RemovePlacement {
        scene_id: SceneId,
        placement_id: PlacementId,
    },
    /// Replace a placement wholesale (the app's Inspector "Apply": one history step), or add it if new.
    UpsertPlacement {
        scene_id: SceneId,
        placement: Placement,
    },
    /// Add a group, or replace the one with the same id (its members move with it).
    UpsertGroup {
        scene_id: SceneId,
        group: GroupDef,
    },
    /// Delete a group: with its members, or ungroup them (they keep their world transform).
    RemoveGroup {
        scene_id: SceneId,
        group_id: GroupId,
        delete_members: bool,
    },
    /// Move a placement into a group, or out with `None`, keeping its world transform.
    SetPlacementGroup {
        scene_id: SceneId,
        placement_id: PlacementId,
        group_id: Option<GroupId>,
    },
    /// Add a light, or replace the one with the same id.
    UpsertLight {
        scene_id: SceneId,
        light: LightDef,
    },
    RemoveLight {
        scene_id: SceneId,
        light_id: String,
    },
    /// Add a shared action (T-061), or replace the one with the same id. Only `placement_path` beats.
    UpsertAction {
        scene_id: SceneId,
        action_id: String,
        beats: Vec<CutBeat>,
    },
    /// Remove a shared action; `action_ref` beats naming it stay, dormant.
    RemoveAction {
        scene_id: SceneId,
        action_id: String,
    },
    UpdateTransform {
        scene_id: SceneId,
        placement_id: PlacementId,
        transform: Transform3D,
    },
    SetPose {
        scene_id: SceneId,
        placement_id: PlacementId,
        pose_or_anim: String,
        anim_time_sec: Option<f32>,
    },
    /// Set (`Some`) or clear (`None`) a placement's seeded pose variation.
    SetPoseVariation {
        scene_id: SceneId,
        placement_id: PlacementId,
        variation: Option<crate::pose::PoseVariation>,
    },
    /// Replace a placement's sockets, lookAt, aimAt and contacts (T-057, T-062, F-036).
    SetRigging {
        scene_id: SceneId,
        placement_id: PlacementId,
        sockets: Vec<crate::rig::Socket>,
        look_at: Option<crate::rig::LookAt>,
        aim_at: Option<crate::rig::AimAt>,
        #[serde(default)]
        contacts: Vec<crate::rig::ContactConstraint>,
    },
    SetVisible {
        scene_id: SceneId,
        placement_id: PlacementId,
        visible: bool,
    },
    /// Add or replace a scene-local assembly of a library asset in the active scene (the library is never written).
    UpsertAssembly {
        asset_id: AssetId,
        assembly: crate::assembly::CharacterAssemblyDef,
    },
    /// Switch a placement to another library asset (e.g. a rebaked character) (T-093).
    SetPlacementAsset {
        scene_id: SceneId,
        placement_id: PlacementId,
        asset_id: AssetId,
    },
    /// Choose the variant a placement wears in an assembly slot (T-069).
    SetAssemblyChoice {
        scene_id: SceneId,
        placement_id: PlacementId,
        slot: String,
        variant: String,
    },
    /// Replace the active scene's licence allowlist for assemblies.
    SetLicenseAllowlist {
        scene_id: SceneId,
        licenses: Vec<String>,
    },
    SetMaterialOverride {
        scene_id: SceneId,
        placement_id: PlacementId,
        slot: String,
        value: String,
    },
    /// Replace a placement's morph target weights (`{}` clears them) (T-089).
    SetMorphWeights {
        scene_id: SceneId,
        placement_id: PlacementId,
        weights: BTreeMap<String, f32>,
    },

    // Photo-Mode camera & cuts
    SetActiveCamera {
        camera: CameraDef,
    },
    SwitchCut {
        cut_id: CutId,
        anchor: CutAnchorMode,
        hard_cut: bool,
    },
    SaveCameraToCut {
        cut_id: CutId,
        anchor: CutAnchorMode,
    },
    /// Replace one anchor's camera of a cut with a given camera (computed framing); the live camera is untouched.
    SetCutCamera {
        cut_id: CutId,
        anchor: CutAnchorMode,
        camera: CameraDef,
    },
    /// Add a timeline beat to a cut, or replace the one with the same id.
    UpsertBeat {
        cut_id: CutId,
        beat: CutBeat,
    },
    RemoveBeat {
        cut_id: CutId,
        beat_id: String,
    },
    /// Set (`Some`) or clear (`None`) one placement's override at one anchor of a cut; the whole entry is replaced.
    SetCutOverride {
        cut_id: CutId,
        anchor: CutAnchorMode,
        placement_id: PlacementId,
        ovr: Option<PlacementOverride>,
    },
    /// Add a cut to the active scene, or replace the one with the same id.
    UpsertCut {
        cut: CutDef,
    },
    RemoveCut {
        cut_id: CutId,
    },
    SetRenderPass {
        pass: RenderPassMode,
    },

    /// Apply several Diffs in order, all or nothing: one history step, effects concatenated.
    /// Must not be empty or contain Undo/Redo.
    Batch {
        diffs: Vec<Diff>,
    },

    // History & recovery (Undo/Redo are resolved by `History`, not `reconcile`)
    Undo,
    Redo,
    RestoreCheckpoint {
        snapshot: Box<AppState>,
    },
}

/// Instructions for derived projections (Bevy runtime, UI). Never carries renderer handles.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "effect", rename_all = "camelCase")]
pub enum SideEffect {
    LoadAsset { asset_id: AssetId },
    SyncPlacement { placement_id: PlacementId },
    DespawnPlacement { placement_id: PlacementId },
    SyncCamera,
    SyncRenderPass,
    RebuildProjection,
}

#[derive(Debug, Clone, Error, PartialEq, Serialize)]
#[serde(tag = "error", content = "detail", rename_all = "camelCase")]
pub enum ReconcileError {
    #[error("unknown asset `{0}`")]
    UnknownAsset(AssetId),
    #[error("unknown scene `{0}`")]
    UnknownScene(SceneId),
    #[error("unknown placement `{0}`")]
    UnknownPlacement(PlacementId),
    #[error("placement `{0}` already exists")]
    DuplicatePlacement(PlacementId),
    #[error("unknown group `{0}`")]
    UnknownGroup(GroupId),
    #[error("unknown cut `{0}` in the active scene")]
    UnknownCut(CutId),
    #[error("no active scene")]
    NoActiveScene,
    #[error("invalid camera: {0}")]
    InvalidCamera(String),
    #[error("invalid value: {0}")]
    Invalid(String),
    #[error("Undo/Redo must go through History")]
    NotReconcilable,
}

pub type Reconciled = (AppState, Vec<SideEffect>);

/// A `#` override must be a colour (`#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`); anything else is a texture file, checked at render time.
pub(crate) fn validate_override(slot: &str, value: &str) -> Result<(), ReconcileError> {
    let Some(hex) = value.strip_prefix('#') else { return Ok(()) };
    if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(ReconcileError::Invalid(format!("material slot `{slot}`: invalid colour `{value}`")))
    }
}

fn validate_camera(c: &CameraDef) -> Result<(), ReconcileError> {
    let finite = c.pos.iter().chain(&c.target).chain([&c.roll_deg]).all(|v| v.is_finite());
    if !finite {
        return Err(ReconcileError::InvalidCamera("non-finite value".into()));
    }
    if !(1.0..=2000.0).contains(&c.focal_length_mm) {
        return Err(ReconcileError::InvalidCamera("focal_length_mm must be in 1..=2000".into()));
    }
    if !(c.sensor_height_mm > 0.0 && c.sensor_height_mm <= 100.0) {
        return Err(ReconcileError::InvalidCamera("sensor_height_mm must be in (0, 100]".into()));
    }
    if c.pos == c.target {
        return Err(ReconcileError::InvalidCamera("pos and target coincide".into()));
    }
    Ok(())
}

fn validate_light(l: &LightDef) -> Result<(), ReconcileError> {
    let bad = |m: &str| Err(ReconcileError::Invalid(format!("light `{}`: {m}", l.id)));
    if l.kind != "directional" && l.kind != "point" {
        return bad("kind must be `directional` or `point`");
    }
    if !(l.intensity.is_finite() && l.intensity >= 0.0) || !l.pos.iter().chain(&l.target).all(|v| v.is_finite()) {
        return bad("intensity must be >= 0 and positions finite");
    }
    // Lights have no textures: only `#` + 3/4/6/8 hex digits (the runtime would silently fall back to white otherwise).
    if crate::lighting::rgba(&l.color_hex).is_some() { Ok(()) } else { bad(&format!("invalid colour `{}`", l.color_hex)) }
}

fn validate_cut(c: &CutDef) -> Result<(), ReconcileError> {
    validate_camera(&c.start.camera)?;
    validate_camera(&c.end.camera)?;
    for (id, o) in c.start.lights.iter().chain(&c.end.lights) {
        if o.intensity.is_none() && o.color_hex.is_none()
            || o.intensity.is_some_and(|v| !v.is_finite() || v < 0.0)
            || o.color_hex.as_deref().is_some_and(|s| crate::lighting::rgba(s).is_none())
        {
            return Err(ReconcileError::Invalid(format!("cut `{}`: invalid light override for `{id}`", c.id)));
        }
    }
    // effective_placements applies these to the projection.
    c.start.placements.values().chain(c.end.placements.values()).try_for_each(|o| {
        if let Some(t) = o.transform.as_ref() {
            validate_transform(t)?;
        }
        if o.anim_time_sec.is_some_and(|time| !time.is_finite()) {
            return Err(ReconcileError::Invalid(format!("cut `{}`: placement animation time must be finite", c.id)));
        }
        if let Some(m) = o.morph_weights.as_ref() {
            validate_morph_weights(m)?;
        }
        Ok(())
    })?;
    crate::beat::validate_all(&c.beats).map_err(ReconcileError::Invalid)
}

fn scene_mut<'a>(s: &'a mut AppState, scene_id: &str) -> Result<&'a mut SceneDoc, ReconcileError> {
    s.scenes.get_mut(scene_id).ok_or_else(|| ReconcileError::UnknownScene(scene_id.into()))
}

fn validate_transform(t: &Transform3D) -> Result<(), ReconcileError> {
    if t.pos.iter().chain(&t.rot).chain(&t.scale).all(|v| v.is_finite()) { Ok(()) } else { Err(ReconcileError::Invalid("non-finite transform".into())) }
}

pub(crate) fn validate_morph_weights(weights: &BTreeMap<String, f32>) -> Result<(), ReconcileError> {
    for (name, &weight) in weights {
        if name.trim().is_empty() {
            return Err(ReconcileError::Invalid("morph target name must not be empty".into()));
        }
        if !weight.is_finite() {
            return Err(ReconcileError::Invalid(format!("morph target `{name}`: weight must be finite")));
        }
    }
    Ok(())
}

fn placement_mut<'a>(s: &'a mut AppState, scene_id: &str, placement_id: &str) -> Result<&'a mut Placement, ReconcileError> {
    s.scenes
        .get_mut(scene_id)
        .ok_or_else(|| ReconcileError::UnknownScene(scene_id.into()))?
        .placements
        .get_mut(placement_id)
        .ok_or_else(|| ReconcileError::UnknownPlacement(placement_id.into()))
}

fn active_cut_mut<'a>(s: &'a mut AppState, cut_id: &str) -> Result<&'a mut CutDef, ReconcileError> {
    let scene_id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
    s.scenes
        .get_mut(&scene_id)
        .ok_or(ReconcileError::NoActiveScene)?
        .cuts
        .iter_mut()
        .find(|c| c.id == cut_id)
        .ok_or_else(|| ReconcileError::UnknownCut(cut_id.into()))
}

/// Pure state transition. Never touches the renderer; the caller applies the side effects.
pub fn reconcile(state: &AppState, diff: Diff) -> Result<Reconciled, ReconcileError> {
    let check = needs_rig_check(&diff);
    let (s, fx) = apply(state, diff)?;
    // Checked on the result, so a Batch is judged by its final state whatever the order of its steps.
    if check {
        s.scenes.values().try_for_each(|scene| crate::rig::validate(scene, &s.library))?;
    }
    s.validate_characters()?;
    Ok((s, fx))
}

/// Edits that can add, break or retarget a socket or lookAt/aimAt reference (deleting placements included).
fn needs_rig_check(diff: &Diff) -> bool {
    match diff {
        Diff::Batch { diffs } => diffs.iter().any(needs_rig_check),
        d => matches!(
            d,
            Diff::ImportAsset { .. }
                | Diff::LoadScene { .. }
                | Diff::AddPlacement { .. }
                | Diff::UpsertPlacement { .. }
                | Diff::SetPlacementCharacter { .. }
                | Diff::SetPlacementAsset { .. }
                | Diff::RemovePlacement { .. }
                | Diff::RemoveGroup { delete_members: true, .. }
                | Diff::SetRigging { .. }
                | Diff::SetCutOverride { .. }
                | Diff::UpsertCut { .. }
        ),
    }
}

/// `reconcile` without the rig check: a Batch applies its steps with this and is checked once at the end.
fn apply(state: &AppState, diff: Diff) -> Result<Reconciled, ReconcileError> {
    let mut s = state.clone();
    let fx = match diff {
        Diff::ImportCharacter { character } => {
            s.characters.insert(character.id.clone(), character);
            vec![SideEffect::RebuildProjection]
        }
        Diff::UpsertCharacter { character } => {
            let id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            s.scenes.get_mut(&id).ok_or(ReconcileError::NoActiveScene)?.character_overrides.insert(character.id.clone(), character);
            vec![SideEffect::RebuildProjection]
        }
        Diff::SetPlacementCharacter { scene_id, placement_id, character_id } => {
            let scene = s.scenes.get(&scene_id).ok_or_else(|| ReconcileError::UnknownScene(scene_id.clone()))?;
            let asset_id = character_id.as_deref().and_then(|id| s.character(scene, id)).map(|c| c.asset_id.clone());
            let p = placement_mut(&mut s, &scene_id, &placement_id)?;
            if let Some(id) = asset_id {
                p.asset_id = id;
            }
            p.character_id = character_id;
            crate::assembly::validate_all_choices(&s)?;
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::ImportAsset { mut asset } => {
            asset.upgrade_poses().map_err(ReconcileError::Invalid)?;
            asset.validate_rigging().map_err(ReconcileError::Invalid)?;
            if let Some(rp) = &asset.rig_profile {
                rp.validate().map_err(ReconcileError::Invalid)?;
            }
            crate::pose::validate_import(&s, &asset)?;
            // The projection reads every `#` value as a colour and fails on a bad one.
            asset.material_slots.iter().try_for_each(|(slot, v)| validate_override(slot, v))?;
            // Provenance must be complete; the licence policy belongs to the scene and is checked when one uses the assembly.
            let replaces_assembly = asset.assembly.is_some() || s.library.get(&asset.id).is_some_and(|old| old.assembly.is_some());
            if let Some(a) = &asset.assembly {
                a.validate(None)?;
            }
            let fx = vec![SideEffect::LoadAsset { asset_id: asset.id.clone() }];
            s.library.insert(asset.id.clone(), asset);
            if replaces_assembly {
                crate::assembly::validate_all_choices(&s)?;
            }
            fx
        }
        Diff::UpsertPose { asset_id, pose } => crate::pose::upsert(&mut s, asset_id, pose)?,
        Diff::SetRigProfile { asset_id, profile } => {
            profile.validate().map_err(ReconcileError::Invalid)?;
            let asset = s.library.get_mut(&asset_id).ok_or_else(|| ReconcileError::UnknownAsset(asset_id.clone()))?;
            asset.rig_profile = Some(profile);
            asset.upgrade_poses().map_err(ReconcileError::Invalid)?;
            crate::pose::validate_import(&s, &s.library[&asset_id])?;
            vec![SideEffect::LoadAsset { asset_id }]
        }
        Diff::UpsertCanonicalPose { pose } => {
            pose.validate().map_err(ReconcileError::Invalid)?;
            let id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            let scene = s.scenes.get_mut(&id).ok_or(ReconcileError::NoActiveScene)?;
            scene.canonical_poses.insert(pose.id.clone(), pose);
            vec![SideEffect::RebuildProjection]
        }
        Diff::UpsertCanonicalClip { clip } => {
            clip.validate().map_err(ReconcileError::Invalid)?;
            let id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            let scene = s.scenes.get_mut(&id).ok_or(ReconcileError::NoActiveScene)?;
            scene.canonical_clips.insert(clip.id.clone(), clip);
            vec![SideEffect::RebuildProjection]
        }
        Diff::UpsertBoneTag { asset_id, tag } => {
            let a = s.library.get_mut(&asset_id).ok_or(ReconcileError::UnknownAsset(asset_id))?;
            if tag.id.trim().is_empty()
                || tag.bone_name.trim().is_empty()
                || crate::lighting::rgba(&tag.color_hex).is_none()
                || !tag.scale.iter().chain(&tag.offset).all(|v| v.is_finite())
            {
                return Err(ReconcileError::Invalid(format!("invalid bone tag `{}`", tag.id)));
            }
            a.bone_tags.retain(|t| t.id != tag.id);
            a.bone_tags.push(tag);
            vec![SideEffect::RebuildProjection]
        }
        Diff::LoadScene { mut scene } => {
            for (id, poses) in &mut scene.pose_overrides {
                if let Some(a) = s.library.get(id) {
                    for pose in poses.values_mut() {
                        pose.upgrade(a).map_err(ReconcileError::Invalid)?;
                    }
                }
            }
            crate::pose::validate_scene_poses(&scene, &s.library)?;
            crate::assembly::validate_scene(&scene, &s.library)?;
            for p in scene.canonical_poses.values() {
                p.validate().map_err(ReconcileError::Invalid)?;
            }
            for c in scene.canonical_clips.values() {
                c.validate().map_err(ReconcileError::Invalid)?;
            }
            for p in scene.placements.values() {
                validate_transform(&p.transform)?;
                crate::pose::validate_variation(p.pose_variation.as_ref())?;
                p.material_overrides.iter().try_for_each(|(slot, v)| validate_override(slot, v))?;
                validate_morph_weights(&p.morph_weights)?;
            }
            scene.groups.values().try_for_each(crate::group::validate_group)?;
            crate::group::check_membership(&scene)?;
            scene.lights.values().try_for_each(validate_light)?;
            scene.cuts.iter().try_for_each(validate_cut)?;
            scene.actions.iter().try_for_each(|(id, beats)| crate::action::validate(id, beats))?;
            s.render_pass = scene.render_pass;
            let selected_cut_id = scene
                .selected_cut_id
                .as_ref()
                .filter(|id| scene.cuts.iter().any(|cut| &cut.id == *id))
                .cloned()
                .or_else(|| scene.cuts.iter().min_by_key(|cut| cut.order).map(|cut| cut.id.clone()));
            scene.selected_cut_id = selected_cut_id.clone();
            s.active_cut_id = selected_cut_id.clone();
            s.active_anchor = CutAnchorMode::Start;
            if let Some(cut) = selected_cut_id.as_ref().and_then(|id| scene.cuts.iter().find(|cut| &cut.id == id)) {
                s.active_camera = cut.start.camera.clone();
            }
            s.active_scene_id = Some(scene.id.clone());
            s.scenes.insert(scene.id.clone(), scene);
            vec![SideEffect::RebuildProjection]
        }
        Diff::AddPlacement { scene_id, placement } => {
            if !s.library.contains_key(&placement.asset_id) {
                return Err(ReconcileError::UnknownAsset(placement.asset_id));
            }
            validate_transform(&placement.transform)?;
            crate::pose::validate_variation(placement.pose_variation.as_ref())?;
            placement.material_overrides.iter().try_for_each(|(slot, v)| validate_override(slot, v))?;
            validate_morph_weights(&placement.morph_weights)?;
            let scene = s.scenes.get_mut(&scene_id).ok_or(ReconcileError::UnknownScene(scene_id))?;
            crate::assembly::validate_choices(scene, &s.library[&placement.asset_id], &placement.assembly_choices)?;
            if placement.group.as_ref().is_some_and(|g| !scene.groups.contains_key(g)) {
                return Err(ReconcileError::UnknownGroup(placement.group.unwrap_or_default()));
            }
            if scene.placements.contains_key(&placement.id) {
                return Err(ReconcileError::DuplicatePlacement(placement.id));
            }
            let fx = vec![SideEffect::LoadAsset { asset_id: placement.asset_id.clone() }, SideEffect::SyncPlacement { placement_id: placement.id.clone() }];
            scene.placements.insert(placement.id.clone(), placement);
            fx
        }
        Diff::RemovePlacement { scene_id, placement_id } => {
            let scene = s.scenes.get_mut(&scene_id).ok_or(ReconcileError::UnknownScene(scene_id))?;
            scene.placements.remove(&placement_id).ok_or_else(|| ReconcileError::UnknownPlacement(placement_id.clone()))?;
            vec![SideEffect::DespawnPlacement { placement_id }]
        }
        Diff::UpsertPlacement { scene_id, placement } => {
            if !s.library.contains_key(&placement.asset_id) {
                return Err(ReconcileError::UnknownAsset(placement.asset_id));
            }
            validate_transform(&placement.transform)?;
            crate::pose::validate_variation(placement.pose_variation.as_ref())?;
            placement.material_overrides.iter().try_for_each(|(slot, v)| validate_override(slot, v))?;
            validate_morph_weights(&placement.morph_weights)?;
            let fx = vec![SideEffect::LoadAsset { asset_id: placement.asset_id.clone() }, SideEffect::SyncPlacement { placement_id: placement.id.clone() }];
            let known = s.scenes.get(&scene_id).ok_or_else(|| ReconcileError::UnknownScene(scene_id.clone()))?;
            crate::assembly::validate_choices(known, &s.library[&placement.asset_id], &placement.assembly_choices)?;
            let scene = scene_mut(&mut s, &scene_id)?;
            if placement.group.as_ref().is_some_and(|g| !scene.groups.contains_key(g)) {
                return Err(ReconcileError::UnknownGroup(placement.group.unwrap_or_default()));
            }
            scene.placements.insert(placement.id.clone(), placement);
            fx
        }
        Diff::UpsertGroup { scene_id, group } => crate::group::upsert(scene_mut(&mut s, &scene_id)?, group)?,
        Diff::RemoveGroup { scene_id, group_id, delete_members } => crate::group::remove(scene_mut(&mut s, &scene_id)?, &group_id, delete_members)?,
        Diff::SetPlacementGroup { scene_id, placement_id, group_id } => crate::group::set_group(scene_mut(&mut s, &scene_id)?, &placement_id, group_id)?,
        Diff::UpsertLight { scene_id, light } => {
            validate_light(&light)?;
            scene_mut(&mut s, &scene_id)?.lights.insert(light.id.clone(), light);
            vec![SideEffect::RebuildProjection]
        }
        Diff::RemoveLight { scene_id, light_id } => {
            scene_mut(&mut s, &scene_id)?.lights.remove(&light_id).ok_or_else(|| ReconcileError::Invalid(format!("no light `{light_id}`")))?;
            vec![SideEffect::RebuildProjection]
        }
        Diff::UpsertAction { scene_id, action_id, beats } => crate::action::upsert(scene_mut(&mut s, &scene_id)?, action_id, beats)?,
        Diff::RemoveAction { scene_id, action_id } => crate::action::remove(scene_mut(&mut s, &scene_id)?, &action_id)?,
        Diff::UpdateTransform { scene_id, placement_id, transform } => {
            validate_transform(&transform)?;
            placement_mut(&mut s, &scene_id, &placement_id)?.transform = transform;
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::SetPose { scene_id, placement_id, pose_or_anim, anim_time_sec } => {
            let p = placement_mut(&mut s, &scene_id, &placement_id)?;
            p.pose_or_anim = Some(pose_or_anim);
            p.anim_time_sec = anim_time_sec;
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::SetPoseVariation { scene_id, placement_id, variation } => {
            crate::pose::validate_variation(variation.as_ref())?;
            placement_mut(&mut s, &scene_id, &placement_id)?.pose_variation = variation;
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::SetRigging { scene_id, placement_id, sockets, look_at, aim_at, contacts } => {
            let p = placement_mut(&mut s, &scene_id, &placement_id)?;
            (p.sockets, p.look_at, p.aim_at, p.contacts) = (sockets, look_at, aim_at, contacts);
            // A socket moves another placement, so the whole projection is rebuilt.
            vec![SideEffect::RebuildProjection]
        }
        Diff::SetVisible { scene_id, placement_id, visible } => {
            placement_mut(&mut s, &scene_id, &placement_id)?.visible = visible;
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::UpsertAssembly { asset_id, assembly } => {
            if !s.library.contains_key(&asset_id) {
                return Err(ReconcileError::UnknownAsset(asset_id));
            }
            assembly.validate(Some(&crate::assembly::allowlist(s.active_scene())))?;
            let scene_id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            s.scenes.get_mut(&scene_id).ok_or(ReconcileError::NoActiveScene)?.assembly_overrides.insert(asset_id, assembly);
            // Placements keep only choices the new definition still offers.
            crate::assembly::validate_all_choices(&s)?;
            vec![SideEffect::RebuildProjection]
        }
        Diff::SetPlacementAsset { scene_id, placement_id, asset_id } => {
            let asset = s.library.get(&asset_id).ok_or_else(|| ReconcileError::UnknownAsset(asset_id.clone()))?.clone();
            let scene = s.scenes.get_mut(&scene_id).ok_or_else(|| ReconcileError::UnknownScene(scene_id.clone()))?;
            let choices = scene.placements.get(&placement_id).ok_or_else(|| ReconcileError::UnknownPlacement(placement_id.clone()))?.assembly_choices.clone();
            if let Some(assembly) = scene.assembly(&asset) {
                assembly.validate(Some(&crate::assembly::allowlist(Some(scene))))?;
            }
            crate::assembly::validate_choices(scene, &asset, &choices)?;
            let p = scene.placements.get_mut(&placement_id).expect("checked");
            p.character_id = None;
            p.asset_id = asset_id;
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::SetAssemblyChoice { scene_id, placement_id, slot, variant } => {
            let asset_id = placement_mut(&mut s, &scene_id, &placement_id)?.asset_id.clone();
            let asset = s.library.get(&asset_id).ok_or(ReconcileError::UnknownAsset(asset_id))?;
            let scene = s.scenes.get(&scene_id).ok_or_else(|| ReconcileError::UnknownScene(scene_id.clone()))?;
            crate::assembly::validate_choices(scene, asset, &BTreeMap::from([(slot.clone(), variant.clone())]))?;
            placement_mut(&mut s, &scene_id, &placement_id)?.assembly_choices.insert(slot, variant);
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::SetLicenseAllowlist { scene_id, licenses } => {
            if licenses.iter().any(|l| l.trim().is_empty()) {
                return Err(ReconcileError::Invalid("license allowlist: empty entry".into()));
            }
            let scene = s.scenes.get_mut(&scene_id).ok_or_else(|| ReconcileError::UnknownScene(scene_id.clone()))?;
            scene.license_allowlist = Some(licenses);
            // A list the scene's own assemblies break would save a scene that cannot reopen.
            crate::assembly::validate_scene(&s.scenes[&scene_id], &s.library)?;
            vec![]
        }
        Diff::SetMaterialOverride { scene_id, placement_id, slot, value } => {
            validate_override(&slot, &value)?;
            placement_mut(&mut s, &scene_id, &placement_id)?.material_overrides.insert(slot, value);
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::SetMorphWeights { scene_id, placement_id, weights } => {
            validate_morph_weights(&weights)?;
            placement_mut(&mut s, &scene_id, &placement_id)?.morph_weights = weights;
            vec![SideEffect::SyncPlacement { placement_id }]
        }
        Diff::SetActiveCamera { camera } => {
            validate_camera(&camera)?;
            s.active_camera = camera;
            vec![SideEffect::SyncCamera]
        }
        Diff::SwitchCut { cut_id, anchor, hard_cut: _ } => {
            let camera = active_cut_mut(&mut s, &cut_id)?.anchor(anchor).camera.clone();
            s.active_cut_id = Some(cut_id);
            if let Some(scene) = s.active_scene_id.as_ref().and_then(|id| s.scenes.get_mut(id)) {
                scene.selected_cut_id = s.active_cut_id.clone();
            }
            s.active_anchor = anchor;
            s.active_camera = camera;
            vec![SideEffect::SyncCamera, SideEffect::RebuildProjection]
        }
        Diff::SaveCameraToCut { cut_id, anchor } => {
            let camera = s.active_camera.clone();
            let cut = active_cut_mut(&mut s, &cut_id)?;
            match anchor {
                CutAnchorMode::Start => cut.start.camera = camera,
                CutAnchorMode::End => cut.end.camera = camera,
            }
            vec![]
        }
        Diff::SetCutCamera { cut_id, anchor, camera } => {
            validate_camera(&camera)?;
            let cut = active_cut_mut(&mut s, &cut_id)?;
            *if anchor == CutAnchorMode::Start { &mut cut.start.camera } else { &mut cut.end.camera } = camera;
            vec![]
        }
        Diff::UpsertBeat { cut_id, beat } => {
            beat.validate().map_err(ReconcileError::Invalid)?;
            let cut = active_cut_mut(&mut s, &cut_id)?;
            if let Some(pos) = cut.beats.iter().position(|b| b.id() == beat.id()) {
                cut.beats[pos] = beat;
                let id = cut.beats[pos].id().map(str::to_owned);
                let mut idx = 0;
                cut.beats.retain(|b| {
                    let keep = idx == pos || b.id() != id.as_deref();
                    idx += 1;
                    keep
                });
            } else {
                cut.beats.push(beat);
            }
            vec![]
        }
        Diff::RemoveBeat { cut_id, beat_id } => {
            let cut = active_cut_mut(&mut s, &cut_id)?;
            let before = cut.beats.len();
            cut.beats.retain(|b| b.id() != Some(beat_id.as_str()));
            if cut.beats.len() == before {
                return Err(ReconcileError::Invalid(format!("cut `{cut_id}` has no beat `{beat_id}`")));
            }
            vec![]
        }
        Diff::SetCutOverride { cut_id, anchor, placement_id, ovr } => {
            if let Some(t) = ovr.as_ref().and_then(|o| o.transform.as_ref()) {
                validate_transform(t)?;
            }
            if ovr.as_ref().and_then(|o| o.anim_time_sec).is_some_and(|time| !time.is_finite()) {
                return Err(ReconcileError::Invalid("cut placement animation time must be finite".into()));
            }
            if let Some(m) = ovr.as_ref().and_then(|o| o.morph_weights.as_ref()) {
                validate_morph_weights(m)?;
            }
            // Clearing never needs the placement: a stale override of a removed placement must stay removable.
            if ovr.is_some() && !s.active_scene().ok_or(ReconcileError::NoActiveScene)?.placements.contains_key(&placement_id) {
                return Err(ReconcileError::UnknownPlacement(placement_id));
            }
            let cut = active_cut_mut(&mut s, &cut_id)?;
            let overrides = &mut if anchor == CutAnchorMode::Start { &mut cut.start } else { &mut cut.end }.placements;
            match ovr {
                Some(o) => overrides.insert(placement_id, o),
                None => overrides.remove(&placement_id),
            };
            vec![SideEffect::RebuildProjection]
        }
        Diff::UpsertCut { cut } => {
            validate_cut(&cut)?;
            let scene_id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            let cuts = &mut scene_mut(&mut s, &scene_id)?.cuts;
            match cuts.iter_mut().find(|c| c.id == cut.id) {
                Some(c) => *c = cut,
                None => cuts.push(cut),
            }
            cuts.sort_by_key(|c| c.order);
            vec![SideEffect::RebuildProjection]
        }
        Diff::RemoveCut { cut_id } => {
            let scene_id = s.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            let cuts = &mut scene_mut(&mut s, &scene_id)?.cuts;
            let before = cuts.len();
            cuts.retain(|c| c.id != cut_id);
            if cuts.len() == before {
                return Err(ReconcileError::UnknownCut(cut_id));
            }
            if s.active_cut_id.as_deref() == Some(cut_id.as_str()) {
                s.active_cut_id = None;
                if let Some(scene) = s.scenes.get_mut(&scene_id) {
                    scene.selected_cut_id = None;
                }
            }
            vec![SideEffect::RebuildProjection]
        }
        Diff::SetRenderPass { pass } => {
            s.render_pass = pass;
            vec![SideEffect::SyncRenderPass]
        }
        Diff::Batch { diffs } => {
            if diffs.is_empty() {
                return Err(ReconcileError::Invalid("empty batch".into()));
            }
            let mut fx = vec![];
            for d in diffs {
                let (next, f) = apply(&s, d)?;
                s = next;
                fx.extend(f);
            }
            fx
        }
        Diff::RestoreCheckpoint { snapshot } => {
            s = *snapshot;
            vec![SideEffect::RebuildProjection]
        }
        Diff::Undo | Diff::Redo => return Err(ReconcileError::NotReconcilable),
    };
    Ok((s, fx))
}
