//! Character assemblies (T-069): reusable library definitions with slot variants, chosen per placement.
//! All three ops go through `Diff`s, so they are validated (provenance, licence allowlist) and undoable.

use super::{ApiError, ApiResult, Service};
use ragatta_core::{Diff, ReconcileError, assembly::CharacterAssemblyDef};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetAssemblyChoiceReq {
    /// Assembly slot (or material slot) to change.
    pub slot: String,
    /// Variant id to wear in that slot.
    pub variant: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetLicenseAllowlistReq {
    /// SPDX-style ids an assembly component may use. Replaces the active scene's list.
    pub licenses: Vec<String>,
}

impl Service {
    pub fn upsert_assembly(&self, asset_id: String, assembly: serde_json::Value) -> ApiResult {
        let assembly: CharacterAssemblyDef = serde_json::from_value(assembly).map_err(|e| ApiError::bad(format!("assembly: {e}")))?;
        self.dispatch_with(|state| {
            let mut asset = state.library.get(&asset_id).ok_or_else(|| ReconcileError::UnknownAsset(asset_id.clone()))?.clone();
            asset.assembly = Some(assembly.clone());
            Ok(Diff::ImportAsset { asset })
        })?;
        Ok(json!({ "assetId": asset_id, "assembly": assembly }))
    }

    pub fn set_assembly_choice(&self, placement_id: String, r: SetAssemblyChoiceReq) -> ApiResult {
        self.dispatch_with(|state| {
            let scene_id = state.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            Ok(Diff::SetAssemblyChoice { scene_id, placement_id: placement_id.clone(), slot: r.slot.clone(), variant: r.variant.clone() })
        })?;
        Ok(json!({ "placementId": placement_id, "slot": r.slot, "variant": r.variant }))
    }

    pub fn set_license_allowlist(&self, r: SetLicenseAllowlistReq) -> ApiResult {
        self.dispatch_with(|state| {
            let scene_id = state.active_scene_id.clone().ok_or(ReconcileError::NoActiveScene)?;
            Ok(Diff::SetLicenseAllowlist { scene_id, licenses: r.licenses.clone() })
        })?;
        Ok(json!({ "licenses": r.licenses }))
    }
}
