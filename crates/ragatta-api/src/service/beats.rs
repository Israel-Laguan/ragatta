//! Timeline beats of a cut: list, upsert, remove. Edits are `Diff`s, so they are validated and undoable like everything else.

use super::{ApiError, ApiResult, Service};
use ragatta_core::{CutBeat, Diff};
use serde_json::{Value, json};

impl Service {
    pub fn list_beats(&self, cut_id: &str) -> ApiResult {
        let state = self.bus.state();
        let cut = state
            .active_scene()
            .and_then(|s| s.cuts.iter().find(|c| c.id == cut_id))
            .ok_or_else(|| ApiError::new(404, "unknownCut", format!("no cut `{cut_id}` in the active scene")))?;
        Ok(json!({ "cutId": cut_id, "durationFrames": cut.duration_frames, "seed": cut.deterministic_seed, "beats": cut.beats }))
    }

    /// `beat` is the beat itself: `{kind, id, startFrame, endFrame, ...}`. The same id replaces the existing beat.
    pub fn upsert_beat(&self, cut_id: String, beat: Value) -> ApiResult {
        let beat: CutBeat = serde_json::from_value(beat).map_err(|e| ApiError::bad(e.to_string()))?;
        self.dispatch(Diff::UpsertBeat { cut_id: cut_id.clone(), beat })?;
        self.list_beats(&cut_id)
    }

    pub fn remove_beat(&self, cut_id: String, beat_id: String) -> ApiResult {
        self.dispatch(Diff::RemoveBeat { cut_id: cut_id.clone(), beat_id })?;
        self.list_beats(&cut_id)
    }
}
