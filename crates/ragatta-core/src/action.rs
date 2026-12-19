//! Shared actions (T-061): scene-level, named lists of `placement_path` beats that cuts play through `action_ref` beats, each on
//! its own timing. A ref is evaluated in place in its cut's beat order; the action's paths run at the ref's source frame.

use crate::beat::{CutBeat, KnownBeat, validate_all};
use crate::diff::{ReconcileError, SideEffect};
use crate::model::{CutDef, SceneDoc};
use std::collections::BTreeMap;

/// A path's active frames within one cut: inline, or shared through an action ref (then clipped to the ref's range).
#[derive(Debug, Clone, PartialEq)]
pub struct PathSpan<'a> {
    pub beat_id: &'a str,
    /// The `action_ref` beat that plays the path, and its action.
    pub via: Option<(&'a str, &'a str)>,
    pub placement_id: &'a str,
    pub start_frame: u32,
    pub end_frame: u32,
}

pub(crate) fn validate(id: &str, beats: &[CutBeat]) -> Result<(), ReconcileError> {
    let bad = |m: String| Err(ReconcileError::Invalid(format!("action `{id}`: {m}")));
    if id.trim().is_empty() {
        return Err(ReconcileError::Invalid("an action needs a non-empty id".into()));
    }
    if beats.is_empty() {
        return bad("needs at least one placement_path beat".into());
    }
    for b in beats {
        match b {
            CutBeat::Known(KnownBeat::PlacementPath { .. }) => {}
            CutBeat::Known(KnownBeat::ActionRef { .. }) => return bad("an action cannot reference another action".into()),
            _ => return bad(format!("only placement_path beats are allowed, not `{}`", b.id().unwrap_or("?"))),
        }
    }
    validate_all(beats).map_err(|e| ReconcileError::Invalid(format!("action `{id}`: {e}")))
}

pub(crate) fn upsert(scene: &mut SceneDoc, id: String, beats: Vec<CutBeat>) -> Result<Vec<SideEffect>, ReconcileError> {
    validate(&id, &beats)?;
    scene.actions.insert(id, beats);
    Ok(vec![SideEffect::RebuildProjection])
}

pub(crate) fn remove(scene: &mut SceneDoc, id: &str) -> Result<Vec<SideEffect>, ReconcileError> {
    scene.actions.remove(id).ok_or_else(|| ReconcileError::Invalid(format!("no action `{id}`")))?;
    Ok(vec![SideEffect::RebuildProjection])
}

/// The source frame and paths an active `action_ref` plays at `frame`; `None` for other beats, outside the range, or a missing action.
pub(crate) fn active<'a>(actions: &'a BTreeMap<String, Vec<CutBeat>>, beat: &KnownBeat, frame: u32) -> Option<(u32, &'a [CutBeat])> {
    let KnownBeat::ActionRef { start_frame, end_frame, action_id, source_start_frame, .. } = beat else { return None };
    if !(*start_frame..=*end_frame).contains(&frame) {
        return None;
    }
    Some((source_start_frame.checked_add(frame - start_frame)?, actions.get(action_id)?))
}

impl SceneDoc {
    /// Every `placement_path` of `cut`, inline or played through an `action_ref`, in beat order with cut-local frame ranges.
    /// Refs to a missing action and shared paths that never run inside their ref's range are left out.
    pub fn cut_paths<'a>(&'a self, cut: &'a CutDef) -> Vec<PathSpan<'a>> {
        let mut out = vec![];
        for b in &cut.beats {
            match b {
                CutBeat::Known(KnownBeat::PlacementPath { id, placement_id, start_frame, end_frame, .. }) => {
                    out.push(PathSpan { beat_id: id, via: None, placement_id, start_frame: *start_frame, end_frame: *end_frame })
                }
                CutBeat::Known(KnownBeat::ActionRef { id: ref_id, start_frame, end_frame, action_id, source_start_frame, .. }) => {
                    let Some(paths) = self.actions.get(action_id) else { continue };
                    // Cut frame f plays source frame source_start + f - start.
                    let shift = i64::from(*start_frame) - i64::from(*source_start_frame);
                    for p in paths {
                        let CutBeat::Known(KnownBeat::PlacementPath { id, placement_id, start_frame: ps, end_frame: pe, .. }) = p else { continue };
                        let lo = (i64::from(*ps) + shift).max(i64::from(*start_frame));
                        let hi = (i64::from(*pe) + shift).min(i64::from(*end_frame));
                        if lo <= hi {
                            let span = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
                            out.push(PathSpan { beat_id: id, via: Some((ref_id, action_id)), placement_id, start_frame: span(lo), end_frame: span(hi) });
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }
}
