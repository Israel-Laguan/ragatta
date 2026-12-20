//! Snapshot Undo/Redo. Stack semantics adapted from Create3D's `c3d-scene-ops`
//! `TransactionManager` (MIT OR Apache-2.0, Create3D Contributors): applying clears redo,
//! undo/redo on an empty stack is a no-op. Snapshots replace inverse ops because `AppState`
//! is small (heavy geometry lives in the content-addressed cache).

use crate::diff::{Diff, ReconcileError, Reconciled, SideEffect, reconcile};
use crate::model::AppState;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const MAX_DEPTH: usize = 256;

/// Signals when a specific history entry is undone. Redo leaves the signal set.
#[derive(Debug)]
pub struct UndoWatch(Arc<AtomicBool>);

impl UndoWatch {
    pub fn was_undone(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug)]
struct Snapshot {
    state: AppState,
    undone: Option<Arc<AtomicBool>>,
}

// Cloned histories can be edited independently, so their undo operations must not signal the original watchers.
impl Clone for Snapshot {
    fn clone(&self) -> Self {
        Self { state: self.state.clone(), undone: None }
    }
}

#[derive(Debug, Clone, Default)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Watches the latest undoable change. A change that ages out of history can no longer be undone.
    pub fn watch_undo(&mut self) -> Option<UndoWatch> {
        let entry = self.undo.last_mut()?;
        Some(UndoWatch(entry.undone.get_or_insert_with(Default::default).clone()))
    }

    /// Apply any `Diff`, including `Undo`/`Redo`, recording history for real mutations.
    pub fn apply(&mut self, state: &AppState, diff: Diff) -> Result<Reconciled, ReconcileError> {
        self.apply_checked(state, diff, |_| Ok(()))
    }

    /// Prepare derived state and check allocations before changing the undo stack.
    pub fn apply_checked<E: From<ReconcileError>>(
        &mut self,
        state: &AppState,
        diff: Diff,
        check: impl FnOnce(&mut AppState) -> Result<(), E>,
    ) -> Result<Reconciled, E> {
        match diff {
            Diff::Undo => Ok(Self::step(&mut self.undo, &mut self.redo, state)),
            Diff::Redo => Ok(Self::step(&mut self.redo, &mut self.undo, state)),
            diff => {
                let mut out = reconcile(state, diff)?;
                check(&mut out.0)?;
                self.undo.push(Snapshot { state: state.clone(), undone: None });
                if self.undo.len() > MAX_DEPTH {
                    self.undo.remove(0);
                }
                self.redo.clear();
                Ok(out)
            }
        }
    }

    fn step(from: &mut Vec<Snapshot>, to: &mut Vec<Snapshot>, state: &AppState) -> Reconciled {
        match from.pop() {
            None => (state.clone(), vec![]),
            Some(prev) => {
                if let Some(undone) = prev.undone {
                    undone.store(true, Ordering::Release);
                }
                to.push(Snapshot { state: state.clone(), undone: None });
                (prev.state, vec![SideEffect::RebuildProjection])
            }
        }
    }
}
