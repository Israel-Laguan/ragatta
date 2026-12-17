//! Baked clip playback: a placement whose `poseOrAnim` names one of the asset's clips shows that clip at `animTimeSec`.
//! The clip is paused and sought, never played, so the result depends only on the requested time, not on wall clock or frame count.
//! A clip id is the animation's name; its glTF animation index is looked up by that name in the file (`AssetDef.clips` may be partial).

use crate::RuntimeError;
use bevy::animation::{
    AnimationPlayer,
    graph::{AnimationGraph, AnimationGraphHandle},
};
use bevy::prelude::*;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// The glTF animation index of the clip named `clip` in the file at `path` (read again when the file's mtime changes).
/// A name the file does not have is an error, never another animation: the library's `clips` disagrees with the model.
pub(super) fn animation_index(path: &str, clip: &str) -> Result<usize, RuntimeError> {
    // Keyed by path; a file rewritten in place (new mtime) is read again.
    type Entry = (Option<std::time::SystemTime>, Vec<String>);
    static NAMES: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    let mut cache = NAMES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let file = Path::new("/").join(path);
    let mtime = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    if cache.get(path).is_none_or(|(t, _)| *t != mtime) {
        let names = ragatta_capture::ingest::read_animation_names(&file).map_err(|e| RuntimeError::Asset(e.to_string()))?;
        cache.insert(path.to_string(), (mtime, names));
    }
    let names = &cache[path].1;
    names
        .iter()
        .position(|n| n == clip)
        .ok_or_else(|| RuntimeError::Asset(format!("clip `{clip}` is not an animation of `{path}` (it has: {})", names.join(", "))))
}

/// Points the scene's animation roots at `clip` and seeks it to `seconds`. Time wraps modulo the clip's duration, so a walk cycle
/// keeps cycling through a long sequence. shortcut: every clip loops; add a per-placement `loop: false` for one-shot clips.
pub(super) fn play_clip(world: &mut World, scene_entities: &[Entity], clip: Handle<AnimationClip>, seconds: f32) -> Result<(), RuntimeError> {
    // A glTF scene gets one player per animated top-level hierarchy; every one of them must show the clip.
    let roots: Vec<Entity> = scene_entities.iter().copied().filter(|&e| world.get::<AnimationPlayer>(e).is_some()).collect();
    if roots.is_empty() {
        return Err(RuntimeError::Asset("the model has no animation root for its clip".into()));
    }
    if !seconds.is_finite() {
        return Err(RuntimeError::Asset(format!("animTimeSec must be finite, got {seconds}")));
    }
    let duration = world.resource::<Assets<AnimationClip>>().get(&clip).map_or(0.0, |c| c.duration());
    let seconds = if duration > 0.0 { seconds.rem_euclid(duration) } else { 0.0 };
    let (graph, node) = AnimationGraph::from_clip(clip);
    let graph = world.resource_mut::<Assets<AnimationGraph>>().add(graph);
    for root in roots {
        let mut e = world.entity_mut(root);
        e.insert(AnimationGraphHandle(graph.clone()));
        e.get_mut::<AnimationPlayer>().expect("filtered above").play(node).pause().seek_to(seconds);
    }
    Ok(())
}
