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
        let mut assembly: CharacterAssemblyDef = serde_json::from_value(assembly).map_err(|e| ApiError::bad(format!("assembly: {e}")))?;
        // Admit each garment as a model before the assembly (and later an export) can point at it.
        for uri in assembly.skin_uris_mut() {
            ragatta_capture::ingest::inspect_gltf(std::path::Path::new(uri.as_str())).map_err(|e| ApiError::bad(format!("assembly garment `{uri}`: {e}")))?;
        }
        self.dispatch_with(|_| Ok(Diff::UpsertAssembly { asset_id: asset_id.clone(), assembly: assembly.clone() }))?;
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
