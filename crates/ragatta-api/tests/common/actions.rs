//! Shared actions (T-061) on the storyboard fixture, over every transport.
use serde_json::{Value, json};

fn walk(speed: f32) -> Value {
    json!({"kind":"placement_path","id":"walk","startFrame":0,"endFrame":99,"placementId":"actor","waypoints":[[0,0,0],[0,0,-100]],"speedMetersPerSec":speed})
}

pub fn run(mut call: impl FnMut(&str, &str, &str, Value, u16) -> Value) {
    let before = call("get_scene", "GET", "scene", json!({}), 200);
    let nested = json!({"kind":"action_ref","id":"r","actionId":"x","startFrame":0,"endFrame":1});
    call("upsert_action", "PUT", "actions/crowd-walk", json!({"id":"crowd-walk","beats":[nested]}), 422);
    call("upsert_action", "PUT", "actions/crowd-walk", json!({"id":"crowd-walk","beats":[{"kind":"placement_path","id":"w"}]}), 422);
    call("remove_action", "DELETE", "actions/crowd-walk", json!({"id":"crowd-walk"}), 422);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before, "rejected edits change nothing");

    // One action, two cuts on their own timing.
    let listed = call("upsert_action", "PUT", "actions/crowd-walk", json!({"id":"crowd-walk","beats":[walk(2.0)]}), 200);
    assert_eq!(listed["actions"]["crowd-walk"][0]["id"], "walk");
    let wide = json!({"kind":"action_ref","id":"a","actionId":"crowd-walk","startFrame":0,"endFrame":23});
    let close = json!({"kind":"action_ref","id":"a","actionId":"crowd-walk","startFrame":2,"endFrame":23,"sourceStartFrame":5});
    call("upsert_beat", "POST", "cuts/wide/beats", json!({"cut_id":"wide","beat":wide}), 200);
    let beats = call("upsert_beat", "POST", "cuts/close/beats", json!({"cut_id":"close","beat":close}), 200);
    // `close` overrides the actor's transform at both anchors, so the shared path conflicts there, in cut-local frames.
    let conflict = beats["warnings"].as_array().unwrap().iter().find(|w| w["actionId"] == "crowd-walk").expect("shared path conflict");
    assert_eq!((conflict["beatId"].clone(), conflict["actionRefId"].clone(), conflict["startFrame"].clone()), (json!("walk"), json!("a"), json!(2)));

    let screen = |call: &mut dyn FnMut(&str, &str, &str, Value, u16) -> Value, cut: &str| {
        let r = call("frame_report", "POST", "capture/frame-report", json!({"cut_id":cut,"frame":12,"width":96,"height":54}), 200);
        r["placements"].as_array().unwrap().iter().find(|p| p["id"] == "actor").unwrap()["screen"].clone()
    };
    let (wide_before, close_before) = (screen(&mut call, "wide"), screen(&mut call, "close"));
    call("upsert_action", "PUT", "actions/crowd-walk", json!({"id":"crowd-walk","beats":[walk(10.0)]}), 200);
    let (wide_after, close_after) = (screen(&mut call, "wide"), screen(&mut call, "close"));
    assert_ne!(wide_before, wide_after, "one edit reaches the wide cut");
    assert_ne!(close_before, close_after, "and the close cut");

    // Save, reopen: the action and both refs persist, and both cuts still play the edit.
    call("save_session", "PUT", "sessions/motion", json!({"name":"motion"}), 200);
    call("open_session", "POST", "sessions/motion/open", json!({"name":"motion"}), 200);
    assert_eq!(call("list_actions", "GET", "actions", json!({}), 200)["actions"]["crowd-walk"][0]["speedMetersPerSec"], 10.0);
    assert_eq!((screen(&mut call, "wide"), screen(&mut call, "close")), (wide_after, close_after));

    // Removing the action leaves both refs dormant, with warnings; undo brings it back.
    let removed = call("remove_action", "DELETE", "actions/crowd-walk", json!({"id":"crowd-walk"}), 200);
    let missing: Vec<_> = removed["warnings"].as_array().unwrap().iter().filter(|w| w["reason"] == "actionMissing").map(|w| w["cutId"].clone()).collect();
    assert_eq!(missing, vec![json!("wide"), json!("close")]);
    assert!(call("inspect_cut", "GET", "cuts/wide", json!({"id":"wide"}), 200)["warnings"].to_string().contains("actionMissing"));
    call("undo", "POST", "undo", json!({}), 200);
    assert_eq!(call("get_scene_summary", "GET", "scene/summary", json!({}), 200)["counts"]["actions"], 1);
}
