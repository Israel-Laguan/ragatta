//! Resource telemetry snapshot, pressure ladder and the preventive `can_accept_diff()` gate.
//! `ragatta-sysmon` fills `ResourceSnapshot`; this module stays pure so it is unit-testable.

use crate::diff::{Diff, reconcile};
use crate::model::{AppState, AssetDef, InstancingMode};
use serde::{Deserialize, Serialize};

const MB: f64 = 1024.0 * 1024.0;
/// Projected usage above this fraction of RAM/VRAM is refused.
pub const SAFE_HEADROOM: f64 = 0.85;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum PressureLevel {
    #[default]
    Normal,
    Soft,
    Hard,
    Emergency,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ResourceSnapshot {
    /// 0 means "unknown": headroom checks are skipped.
    pub ram_total_mb: u64,
    pub ram_available_mb: u64,
    pub rss_mb: u64,
    pub psi_memory_some_avg10: f32,
    pub psi_memory_full_avg10: f32,
    pub psi_cpu_some_avg10: f32,
    pub vram_used_mb: Option<u64>,
    pub vram_total_mb: Option<u64>,
    pub pressure_level: PressureLevel,
}

impl ResourceSnapshot {
    pub fn ram_used_mb(&self) -> u64 {
        self.ram_total_mb.saturating_sub(self.ram_available_mb)
    }

    fn ratio(used: u64, total: u64) -> f64 {
        if total == 0 { 0.0 } else { used as f64 / total as f64 }
    }

    /// Degradation ladder: the worst of RAM ratio, VRAM ratio and PSI stall percentages.
    pub fn classify(&self) -> PressureLevel {
        let ram = Self::ratio(self.ram_used_mb(), self.ram_total_mb);
        let vram = match (self.vram_used_mb, self.vram_total_mb) {
            (Some(u), Some(t)) => Self::ratio(u, t),
            _ => 0.0,
        };
        let used = ram.max(vram);
        let (some, full) = (self.psi_memory_some_avg10, self.psi_memory_full_avg10);
        if used >= 0.95 || full >= 20.0 {
            PressureLevel::Emergency
        } else if used >= SAFE_HEADROOM || full >= 5.0 || some >= 40.0 {
            PressureLevel::Hard
        } else if used >= 0.75 || some >= 10.0 {
            PressureLevel::Soft
        } else {
            PressureLevel::Normal
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "reason", rename_all = "camelCase")]
pub enum ResourceBlockReason {
    EmergencyFreeze,
    RamHeadroom { projected_ratio: f64, limit: f64, estimate_mb: f64 },
    VramHeadroom { projected_ratio: f64, limit: f64, estimate_mb: f64 },
}

impl std::fmt::Display for ResourceBlockReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (kind, projected, limit, mb) = match *self {
            Self::EmergencyFreeze => return f.write_str("Emergency pressure freezes new allocations and scene loads"),
            Self::RamHeadroom { projected_ratio, limit, estimate_mb } => ("RAM", projected_ratio, limit, estimate_mb),
            Self::VramHeadroom { projected_ratio, limit, estimate_mb } => ("VRAM", projected_ratio, limit, estimate_mb),
        };
        write!(f, "{kind} would reach {:.1}% (+{mb:.2} MiB), above the {:.0}% limit", projected * 100., limit * 100.)
    }
}

pub struct ResourcePolicy;

impl Diff {
    pub fn changes_character_geometry(&self) -> bool {
        match self {
            Self::Batch { diffs } => diffs.iter().any(Self::changes_character_geometry),
            Self::ImportAsset { .. }
            | Self::SetRigProfile { .. }
            | Self::LoadScene { .. }
            | Self::RestoreCheckpoint { .. }
            | Self::AddPlacement { .. }
            | Self::UpsertPlacement { .. }
            | Self::RemovePlacement { .. }
            | Self::RemoveGroup { .. }
            | Self::SetPlacementAsset { .. }
            | Self::SetPlacementCharacter { .. }
            | Self::UpsertAssembly { .. }
            | Self::SetAssemblyChoice { .. }
            | Self::ImportCharacter { .. }
            | Self::UpsertCharacter { .. } => true,
            _ => false,
        }
    }
}

impl ResourcePolicy {
    /// Charge each distinct character and compiled outfit once, even when a common
    /// base was already imported. Skinning buffers belong to individual placements.
    pub fn check_compiled(state: &AppState, next: &AppState, snap: &ResourceSnapshot) -> Result<(), ResourceBlockReason> {
        let mut resident = std::collections::BTreeSet::new();
        let mut textures = std::collections::BTreeSet::new();
        let key =
            |s: &AppState, id: &str, a: &AssetDef| (s.active_scene().and_then(|sc| sc.placements.get(id)).and_then(|p| p.character_id.clone()), a.id.clone());
        for (id, a) in &state.compiled {
            resident.insert(key(state, id, a));
            textures.insert((&a.id, &a.content_hash));
        }
        let mut cost = 0u64;
        for (id, a) in &next.compiled {
            let m = &a.memory_estimate;
            let k = key(next, id, a);
            if state.compiled.get(id).is_none_or(|prev| key(state, id, prev) != k) {
                cost = cost.saturating_add(m.skinning_bytes);
            }
            if resident.insert(k) {
                cost = cost.saturating_add(m.geometry_bytes);
                if textures.insert((&a.id, &a.content_hash)) {
                    cost = cost.saturating_add(m.texture_bytes);
                }
            }
        }
        if cost == 0 {
            return Ok(());
        }
        Self::headroom(snap, cost, cost)
    }

    /// RAM/VRAM bytes a diff would newly allocate. Shared assets are counted once,
    /// except per-instance skinning buffers for cloned skinned rigs.
    fn estimate(state: &AppState, diff: &Diff) -> Option<(u64, u64)> {
        let bytes = |a: &AssetDef, already_resident: bool| {
            let m = &a.memory_estimate;
            let skin = if a.instancing_mode == InstancingMode::CloneSkinned { m.skinning_bytes } else { 0 };
            let shared = if already_resident { 0 } else { m.geometry_bytes + m.texture_bytes };
            let total = shared + skin;
            (total, total)
        };
        match diff {
            Diff::AddPlacement { scene_id, placement } | Diff::UpsertPlacement { scene_id, placement } if placement.character_id.is_some() => {
                let scene = state.scenes.get(scene_id)?;
                let same = |p: &crate::Placement| p.character_id == placement.character_id && p.assembly_choices == placement.assembly_choices;
                if scene.placements.get(&placement.id).is_some_and(same) {
                    return None;
                }
                Some(bytes(state.library.get(&placement.asset_id)?, scene.placements.values().any(same)))
            }
            Diff::SetPlacementCharacter { .. } | Diff::ImportCharacter { .. } | Diff::UpsertCharacter { .. } => Some((0, 0)),
            // Re-importing the same content (an Inspector edit) loads no new geometry or textures.
            Diff::ImportAsset { asset } => Some(bytes(asset, state.library.get(&asset.id).is_some_and(|old| old.content_hash == asset.content_hash))),
            // Editing a placement in place (same id, same asset) loads nothing new: no estimate, like UpdateTransform.
            Diff::UpsertPlacement { scene_id, placement }
                if state.scenes.get(scene_id).and_then(|s| s.placements.get(&placement.id)).is_some_and(|p| p.asset_id == placement.asset_id) =>
            {
                None
            }
            Diff::AddPlacement { scene_id, placement } | Diff::UpsertPlacement { scene_id, placement } => {
                let asset = state.library.get(&placement.asset_id)?;
                let resident = state.scenes.get(scene_id).is_some_and(|s| s.placements.values().any(|p| p.asset_id == placement.asset_id));
                Some(bytes(asset, resident))
            }
            Diff::LoadScene { .. } => Some((0, 0)),
            Diff::Batch { diffs } => Self::estimate_batch(state, diffs),
            _ => None,
        }
    }

    /// A batch allocates the sum of its members, each estimated against the state the earlier ones leave behind.
    fn estimate_batch(state: &AppState, diffs: &[Diff]) -> Option<(u64, u64)> {
        if let [only] = diffs {
            return Self::estimate(state, only);
        }
        let mut state = state.clone();
        let mut total: Option<(u64, u64)> = None;
        for d in diffs {
            if let Some((r, v)) = Self::estimate(&state, d) {
                let (tr, tv) = total.unwrap_or_default();
                total = Some((tr + r, tv + v));
            }
            // A member that does not apply is rejected by reconcile; the estimate so far still stands.
            let Ok((next, _)) = reconcile(&state, d.clone()) else { break };
            state = next;
        }
        total
    }

    /// The shared freeze check is sufficient for LoadScene, whose estimated cost is zero.
    pub fn can_allocate(snap: &ResourceSnapshot) -> Result<(), ResourceBlockReason> {
        if snap.pressure_level == PressureLevel::Emergency { Err(ResourceBlockReason::EmergencyFreeze) } else { Ok(()) }
    }

    pub fn can_accept_diff(state: &AppState, diff: &Diff, snap: &ResourceSnapshot) -> Result<(), ResourceBlockReason> {
        let Some((ram, vram)) = Self::estimate(state, diff) else { return Ok(()) };
        Self::headroom(snap, ram, vram)
    }
    fn headroom(snap: &ResourceSnapshot, ram: u64, vram: u64) -> Result<(), ResourceBlockReason> {
        Self::can_allocate(snap)?;
        if snap.ram_total_mb > 0 {
            let projected = (snap.ram_used_mb() as f64 + ram as f64 / MB) / snap.ram_total_mb as f64;
            if ram > 0 && projected > SAFE_HEADROOM {
                return Err(ResourceBlockReason::RamHeadroom { projected_ratio: projected, limit: SAFE_HEADROOM, estimate_mb: ram as f64 / MB });
            }
        }
        if let (Some(used), Some(total)) = (snap.vram_used_mb, snap.vram_total_mb) {
            let projected = (used as f64 + vram as f64 / MB) / total.max(1) as f64;
            if vram > 0 && projected > SAFE_HEADROOM {
                return Err(ResourceBlockReason::VramHeadroom { projected_ratio: projected, limit: SAFE_HEADROOM, estimate_mb: vram as f64 / MB });
            }
        }
        Ok(())
    }
}
