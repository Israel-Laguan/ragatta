//! Shared timestamp edits and path precedence checks on the storyboard fixture.
use serde_json::{Value, json};

pub fn run(mut call: impl FnMut(&str, &str, &str, Value, u16) -> Value) {
    let before = call("get_scene", "GET", "scene", json!({}), 200);
    let error = call("update_placement", "PATCH", "placements/partner", json!({"id":"partner","anim_time_sec":1,"visible":false}), 400);
    assert!(error["detail"].as_str().unwrap().contains("pose_or_anim"));
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);
    let edit = call("update_placement", "PATCH", "placements/actor", json!({"id":"actor","anim_time_sec":0.25}), 200);
    assert_eq!(edit["placement"]["poseOrAnim"], "clip0");
    assert_eq!(edit["placement"]["animTimeSec"], 0.25);
    call("undo", "POST", "undo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);

    let clear = json!({"id":"close","placement_id":"actor","anchor":"end","clear":true});
    call("set_cut_override", "PUT", "cuts/close/overrides/actor", clear, 200);
    let beat = json!({"kind":"placement_path","id":"walk","placementId":"actor","startFrame":4,"endFrame":12,"waypoints":[[0,0,0]],"speedMetersPerSec":0});
    let result = call("upsert_beat", "POST", "cuts/close/beats", json!({"cut_id":"close","beat":beat}), 200);
    let warning = &result["warnings"][0];
    assert_eq!(warning["reason"], "placementPathOverridesPosition");
    assert_eq!(warning["placementId"], "actor");
    assert_eq!(warning["anchors"], json!(["start"]));
    assert_eq!(warning["beatId"], "walk");
    assert_eq!(call("list_beats", "GET", "cuts/close/beats", json!({"id":"close"}), 200)["warnings"], result["warnings"]);
    let args = json!({"id":"close","placement_id":"actor","anchor":"end","transform":{"pos":[1,0,0]}});
    let edited = call("set_cut_override", "PUT", "cuts/close/overrides/actor", args, 200);
    assert_eq!(edited["warnings"][0]["anchors"], json!(["end"]));
    let cut = &call("get_scene", "GET", "scene", json!({}), 200)["scene"]["cuts"][1];
    let upsert = call("upsert_cut", "PUT", "cuts", json!({"cut":cut}), 200);
    assert_eq!(upsert["warnings"][0]["anchors"], json!(["start", "end"]));
    let removed = call("remove_beat", "DELETE", "cuts/close/beats/walk", json!({"cut_id":"close","beat_id":"walk"}), 200);
    assert_eq!(removed["warnings"], json!([]));

    // T-058, T-056 and F-033 contracts; `overrides/bulk` must not be taken for a placement id.
    let before = call("get_scene", "GET", "scene", json!({}), 200);
    let args = json!({"id":"wide","placement_ids":["actor","partner"],"anchor":"end","visible":false});
    let bulk = call("apply_cut_overrides", "PUT", "cuts/wide/overrides/bulk", args, 200);
    assert_eq!(bulk["placementIds"], json!(["actor", "partner"]));
    assert!(call("get_scene", "GET", "scene", json!({}), 200)["scene"]["placements"]["bulk"].is_null());
    call("apply_cut_overrides", "PUT", "cuts/wide/overrides/bulk", json!({"id":"wide","placement_ids":["actor","ghost"],"visible":false}), 404);
    call("undo", "POST", "undo", json!({}), 200);
    let faced = call("face_placement", "POST", "placements/partner/face", json!({"id":"partner","scope":"base","point":[5,0,0]}), 200);
    assert_eq!(faced["placementId"], "partner");
    call("face_placement", "POST", "placements/partner/face", json!({"id":"partner","scope":"base","point":[2,9,0]}), 400);
    call("undo", "POST", "undo", json!({}), 200);
    call("frame_cut", "POST", "cuts/wide/frame", json!({"id":"wide","targets":[]}), 400);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);
}
