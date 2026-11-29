//! Snapshot Undo/Redo. Stack semantics adapted from Create3D's `c3d-scene-ops`
//! `TransactionManager` (MIT OR Apache-2.0, Create3D Contributors): applying clears redo,
//! undo/redo on an empty stack is a no-op. Snapshots replace inverse ops because `AppState`
//! is small (heavy geometry lives in the content-addressed cache).

use crate::diff::{Diff, ReconcileError, Reconciled, SideEffect, reconcile};
use crate::model::AppState;

const MAX_DEPTH: usize = 256;

#[derive(Debug, Clone, Default)]
pub struct History {
    undo: Vec<AppState>,
    redo: Vec<AppState>,
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Apply any `Diff`, including `Undo`/`Redo`, recording history for real mutations.
    pub fn apply(&mut self, state: &AppState, diff: Diff) -> Result<Reconciled, ReconcileError> {
        match diff {
            Diff::Undo => Ok(Self::step(&mut self.undo, &mut self.redo, state)),
            Diff::Redo => Ok(Self::step(&mut self.redo, &mut self.undo, state)),
            diff => {
                let out = reconcile(state, diff)?;
                self.undo.push(state.clone());
                if self.undo.len() > MAX_DEPTH {
                    self.undo.remove(0);
                }
                self.redo.clear();
                Ok(out)
            }
        }
    }

    fn step(from: &mut Vec<AppState>, to: &mut Vec<AppState>, state: &AppState) -> Reconciled {
        match from.pop() {
            None => (state.clone(), vec![]),
            Some(prev) => {
                to.push(state.clone());
                (prev, vec![SideEffect::RebuildProjection])
            }
        }
    }
}
