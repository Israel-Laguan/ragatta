use ragatta_app::viewport::LiveScene;
use ragatta_core::{AppState, Diff, PressureLevel, ResourcePolicy, ResourceSnapshot};
use serde_json::json;

#[test]
fn preflight_matches_policy_at_each_level_and_reports_projected_cost() {
    let mut live = LiveScene::new(AppState::default());
    let scene = serde_json::from_value(json!({"schemaVersion":1,"id":"s","name":"s"})).unwrap();
    let load = Diff::LoadScene { scene };
    assert!(live.load_gate().is_err());
    live.finish_loading();
    let mut asset: ragatta_core::AssetDef = serde_json::from_value(json!({"id":"box","name":"box","sourceUri":"builtin:box"})).unwrap();
    asset.memory_estimate.geometry_bytes = 4 * 1024 * 1024;
    let import = Diff::ImportAsset { asset };
    for used in [40, 82, 88, 99] {
        for ram in [true, false] {
            let mut s = if ram {
                ResourceSnapshot { ram_total_mb: 100, ram_available_mb: 100 - used, ..Default::default() }
            } else {
                ResourceSnapshot { vram_total_mb: Some(100), vram_used_mb: Some(used), ..Default::default() }
            };
            s.pressure_level = s.classify();
            live.resources = s;
            assert_eq!(live.load_gate(), live.gate(&load));
            assert_eq!(live.load_gate().is_err(), live.resources.pressure_level == PressureLevel::Emergency);
            let result = live.gate(&import);
            assert_eq!(result, ResourcePolicy::can_accept_diff(&live.state, &import, &live.resources).map_err(|e| e.to_string()));
            if used == 82 || used == 88 {
                let reason = result.unwrap_err();
                assert!(reason.starts_with(if ram { "RAM" } else { "VRAM" }) && reason.contains("4.00 MiB") && reason.contains("85%"));
            }
            assert!(live.gate(&Diff::Undo).is_ok());
        }
    }
}

#[test]
fn batch_gate_counts_combined_allocation() {
    let mut live = LiveScene::new(AppState::default());
    live.finish_loading();
    live.resources = ResourceSnapshot { ram_total_mb: 100, ram_available_mb: 20, pressure_level: PressureLevel::Soft, ..Default::default() };
    let diffs = ["a", "b"]
        .into_iter()
        .map(|id| {
            let mut asset: ragatta_core::AssetDef = serde_json::from_value(json!({"id":id,"name":id,"sourceUri":"builtin:box"})).unwrap();
            asset.memory_estimate.geometry_bytes = 3 * 1024 * 1024;
            Diff::ImportAsset { asset }
        })
        .collect::<Vec<_>>();
    assert!(diffs.iter().all(|d| live.gate(d).is_ok()));
    assert!(live.gate(&Diff::Batch { diffs }).unwrap_err().contains("6.00 MiB"));
}
