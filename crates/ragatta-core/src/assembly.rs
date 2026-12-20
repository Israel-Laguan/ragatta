//! Character assemblies (T-069): a reusable skeleton with named mesh and material slots, each slot offering variants.
//! Every component carries provenance, checked against a licence allowlist before the assembly enters the library.

use crate::diff::ReconcileError;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Licences accepted when the active scene sets no list of its own.
pub const DEFAULT_LICENSES: [&str; 2] = ["CC0-1.0", "CC-BY-4.0"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Provenance {
    pub author: String,
    pub source_url: String,
    pub version: String,
    pub license: String,
}

/// One mesh a slot can wear. `Skin` is a separate skinned glTF rebound onto the assembly skeleton (primary path); `Node` is a node
/// of the bundled glTF whose visibility is toggled (fast path).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum Component {
    Skin {
        source_uri: String,
        provenance: Provenance,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        hide_regions: Vec<String>,
    },
    Node {
        node: String,
        provenance: Provenance,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        hide_regions: Vec<String>,
    },
}

impl Component {
    pub fn hidden(&self) -> &[String] {
        match self {
            Self::Skin { hide_regions, .. } | Self::Node { hide_regions, .. } => hide_regions,
        }
    }
    pub fn provenance(&self) -> &Provenance {
        match self {
            Component::Skin { provenance, .. } | Component::Node { provenance, .. } => provenance,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SlotDef {
    /// Variant id -> component. The first variant (by id) is worn when a placement makes no choice.
    pub variants: BTreeMap<String, Component>,
}

/// Vertex indices are local to a glTF primitive, never shared across primitives.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VertexGroup {
    pub mesh: usize,
    pub primitive: usize,
    pub vertices: Vec<u32>,
}

/// Library definition of an assembled character. Placements pick one variant per slot (`Placement.assembly_choices`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CharacterAssemblyDef {
    /// Rig the skinned components must share; compared with the placed asset's skeleton id.
    pub skeleton: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub body_regions: BTreeMap<String, Vec<VertexGroup>>,
    pub slots: BTreeMap<String, SlotDef>,
    /// Material slot -> variant -> `#RRGGBB` or texture path (placement `material_overrides` still win).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, BTreeMap<String, String>>,
}

impl CharacterAssemblyDef {
    /// The component a placement wears in `slot`: its choice, else the first variant.
    pub fn worn(&self, slot: &str, choices: &BTreeMap<String, String>) -> Option<(&str, &Component)> {
        let variants = &self.slots.get(slot)?.variants;
        let id = choices.get(slot).filter(|v| variants.contains_key(*v)).or_else(|| variants.keys().next())?;
        variants.get_key_value(id).map(|(k, c)| (k.as_str(), c))
    }

    /// Every skin component's file path, for resolving or rewriting.
    pub fn skin_uris_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.slots.values_mut().flat_map(|s| s.variants.values_mut()).filter_map(|c| match c {
            Component::Skin { source_uri, .. } => Some(source_uri),
            Component::Node { .. } => None,
        })
    }

    /// Reject missing provenance, licences outside `allow` (`None`: the policy is the scene's, checked when it uses the assembly), empty slots and bad colours. Applies nothing.
    pub fn validate(&self, allow: Option<&[String]>) -> Result<(), ReconcileError> {
        let bad = |m: String| Err(ReconcileError::Invalid(m));
        if self.skeleton.trim().is_empty() {
            return bad("assembly: skeleton is empty".into());
        }
        if self.slots.is_empty() {
            return bad("assembly: no slots".into());
        }
        for (slot, def) in &self.slots {
            if def.variants.is_empty() {
                return bad(format!("assembly slot `{slot}`: no variants"));
            }
            for (variant, c) in &def.variants {
                for region in c.hidden() {
                    if region.trim().is_empty() || self.body_regions.get(region).is_none_or(|g| g.is_empty() || g.iter().any(|g| g.vertices.is_empty())) {
                        return bad(format!("unknown or empty body region {region}"));
                    }
                }
                let p = c.provenance();
                let name = format!("assembly slot `{slot}` variant `{variant}`");
                if [&p.author, &p.source_url, &p.version, &p.license].iter().any(|f| f.trim().is_empty()) {
                    return bad(format!("{name}: provenance needs author, sourceUrl, version and license"));
                }
                if let Some(allow) = allow.filter(|a| !a.iter().any(|l| l == &p.license)) {
                    return bad(format!("{name}: license `{}` is not in the allowlist [{}]", p.license, allow.join(", ")));
                }
                match c {
                    Component::Skin { source_uri, .. } if source_uri.trim().is_empty() => return bad(format!("{name}: sourceUri is empty")),
                    Component::Node { node, .. } if node.trim().is_empty() => return bad(format!("{name}: node is empty")),
                    _ => {}
                }
            }
        }
        for (slot, variants) in &self.materials {
            variants.values().try_for_each(|v| crate::diff::validate_override(slot, v))?;
        }
        Ok(())
    }
}

impl SceneDoc {
    /// The assembly of `asset`: this scene's override, else the library's.
    pub fn assembly<'a>(&'a self, asset: &'a AssetDef) -> Option<&'a CharacterAssemblyDef> {
        self.assembly_overrides.get(&asset.id).or(asset.assembly.as_ref())
    }
}

/// A placement's choices must name real slots and variants of `asset`'s assembly in `scene`.
pub fn validate_choices(scene: &SceneDoc, asset: &AssetDef, choices: &BTreeMap<String, String>) -> Result<(), ReconcileError> {
    check_variants(scene.assembly(asset), &asset.id, choices)
}

pub(crate) fn check_variants(assembly: Option<&CharacterAssemblyDef>, asset_id: &str, choices: &BTreeMap<String, String>) -> Result<(), ReconcileError> {
    if choices.is_empty() {
        return Ok(());
    }
    let a = assembly.ok_or_else(|| ReconcileError::Invalid(format!("asset `{asset_id}` has no assembly")))?;
    for (slot, variant) in choices {
        let ok = a.slots.get(slot).is_some_and(|s| s.variants.contains_key(variant)) || a.materials.get(slot).is_some_and(|m| m.contains_key(variant));
        if !ok {
            return Err(ReconcileError::Invalid(format!("asset `{asset_id}`: no slot `{slot}` variant `{variant}`")));
        }
    }
    Ok(())
}

/// A loading scene: its assemblies pass its own allowlist, and every placement's choices name real slots and variants.
pub fn validate_scene(scene: &SceneDoc, library: &BTreeMap<AssetId, AssetDef>) -> Result<(), ReconcileError> {
    let allow = allowlist(Some(scene));
    for id in scene.assembly_overrides.keys() {
        library.get(id).ok_or_else(|| ReconcileError::UnknownAsset(id.clone()))?;
    }
    // Overrides, and the library assemblies of every placed asset that no override replaces, pass the scene's own policy.
    let placed: std::collections::BTreeSet<&AssetId> = scene.placements.values().map(|p| &p.asset_id).collect();
    for asset in placed.into_iter().filter_map(|id| library.get(id)) {
        if let Some(a) = scene.assembly(asset) {
            a.validate(Some(&allow))?;
        }
    }
    scene.assembly_overrides.values().try_for_each(|a| a.validate(Some(&allow)))?;
    for p in scene.placements.values() {
        if let Some(asset) = library.get(&p.asset_id) {
            validate_choices(scene, asset, &p.assembly_choices)?;
        }
    }
    Ok(())
}

/// Every placement of every scene still names a real slot and variant of its asset's effective assembly.
pub fn validate_all_choices(s: &AppState) -> Result<(), ReconcileError> {
    for scene in s.scenes.values() {
        for p in scene.placements.values().filter(|p| !p.assembly_choices.is_empty()) {
            if let Some(asset) = s.library.get(&p.asset_id) {
                validate_choices(scene, asset, &p.assembly_choices)?;
            }
        }
    }
    Ok(())
}

pub fn allowlist(scene: Option<&SceneDoc>) -> Vec<String> {
    scene.and_then(|s| s.license_allowlist.clone()).unwrap_or_else(|| DEFAULT_LICENSES.map(String::from).to_vec())
}
