//! Reusable humanoid identities. A scene can shadow a library entry without editing the shared file.
use crate::{AppState, AssetDef, AssetId, AssetKind, Placement, ReconcileError, SceneDoc, assembly};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type CharacterId = String;

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Proportions {
    #[serde(default = "one")]
    pub height: f32,
    #[serde(default = "one")]
    pub arms: f32,
    #[serde(default = "one")]
    pub legs: f32,
}

fn one() -> f32 {
    1.0
}

impl Default for Proportions {
    fn default() -> Self {
        Self { height: 1.0, arms: 1.0, legs: 1.0 }
    }
}

impl Proportions {
    pub fn validate(&self) -> Result<(), String> {
        for (name, v) in [("height", self.height), ("arms", self.arms), ("legs", self.legs)] {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!("proportion `{name}` must be finite and > 0, got {v}"));
            }
        }
        Ok(())
    }
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CharacterDef {
    pub id: CharacterId,
    pub asset_id: AssetId,
    #[serde(default)]
    pub proportions: Proportions,
    #[serde(default)]
    pub morph_weights: BTreeMap<String, f32>,
    #[serde(default)]
    pub assembly_choices: BTreeMap<String, String>,
}

impl CharacterDef {
    pub fn validate(&self, library: &BTreeMap<AssetId, AssetDef>, scene: Option<&SceneDoc>) -> Result<(), ReconcileError> {
        let invalid = ReconcileError::Invalid;
        if self.id.trim().is_empty() {
            return Err(invalid("empty character id".into()));
        }
        self.proportions.validate().map_err(invalid)?;
        crate::diff::validate_morph_weights(&self.morph_weights)?;
        let a = library.get(&self.asset_id).ok_or_else(|| ReconcileError::UnknownAsset(self.asset_id.clone()))?;
        if a.kind != AssetKind::Character || a.rig_profile.is_none() || a.source_uri.starts_with("builtin:") {
            return Err(invalid(format!("character {} requires a profiled humanoid asset", self.id)));
        }
        let asm = scene.map_or(a.assembly.as_ref(), |s| s.assembly(a));
        assembly::check_variants(asm, &a.id, &self.assembly_choices)
    }
}

impl AppState {
    pub fn character<'a>(&'a self, scene: &'a SceneDoc, id: &str) -> Option<&'a CharacterDef> {
        scene.character_overrides.get(id).or_else(|| self.characters.get(id))
    }

    pub fn apply_character(&self, scene: &SceneDoc, p: &mut Placement) {
        if let Some(c) = p.character_id.as_deref().and_then(|id| self.character(scene, id)) {
            for (slot, v) in &c.assembly_choices {
                p.assembly_choices.entry(slot.clone()).or_insert_with(|| v.clone());
            }
            if let Some(asset) = self.library.get(&p.asset_id) {
                let mut weights = crate::sequence::canonical_morph_weights(&c.morph_weights, &asset.morph_targets);
                weights.extend(crate::sequence::canonical_morph_weights(&p.morph_weights, &asset.morph_targets));
                p.morph_weights = weights;
            }
        }
    }

    pub fn validate_characters(&self) -> Result<(), ReconcileError> {
        for (id, c) in &self.characters {
            if id != &c.id {
                return Err(ReconcileError::Invalid(format!("inconsistent character id {id}")));
            }
            c.validate(&self.library, None)?;
        }
        for scene in self.scenes.values() {
            for (id, c) in &scene.character_overrides {
                if id != &c.id {
                    return Err(ReconcileError::Invalid(format!("inconsistent character id {id}")));
                }
                c.validate(&self.library, Some(scene))?;
            }
            for p in scene.placements.values() {
                let Some(id) = &p.character_id else { continue };
                let c = self.character(scene, id).ok_or_else(|| ReconcileError::Invalid(format!("unknown character {id}")))?;
                if c.asset_id != p.asset_id {
                    return Err(ReconcileError::Invalid(format!("character {id} requires asset {}", c.asset_id)));
                }
                c.validate(&self.library, Some(scene))?;
                if let Some(a) = scene.assembly(&self.library[&p.asset_id]) {
                    a.validate(Some(&assembly::allowlist(Some(scene))))?;
                }
            }
        }
        Ok(())
    }
}
