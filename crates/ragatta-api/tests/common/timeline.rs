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

    let beats_before = call("list_beats", "GET", "cuts/close/beats", json!({"id":"close"}), 200)["beats"].clone();
    // T-055: a follow over both anchors warns that it replaces their cameras; a missing placement leaves it dormant.
    let follow =
        json!({"kind":"camera_follow","id":"track","placementId":"actor","startFrame":0,"endFrame":9999,"offsetM":[3.2,1.55,0],"lookOffsetM":[0,1.35,0]});
    let result = call("upsert_beat", "POST", "cuts/close/beats", json!({"cut_id":"close","beat":follow}), 200);
    assert_eq!(result["warnings"][0]["reason"], "cameraFollowOverridesCamera");
    assert_eq!(result["warnings"][0]["anchors"], json!(["start", "end"]));
    let saved = call("save_camera_to_cut", "POST", "cuts/close/save-camera", json!({"id":"close","anchor":"end"}), 200);
    assert_eq!(saved["warnings"][0]["anchors"], json!(["end"]));
    call("undo", "POST", "undo", json!({}), 200);
    let ghost = json!({"kind":"camera_follow","id":"track","placementId":"ghost","startFrame":0,"endFrame":3,"offsetM":[1,0,0]});
    let dormant = call("upsert_beat", "POST", "cuts/close/beats", json!({"cut_id":"close","beat":ghost}), 200);
    assert_eq!(dormant["warnings"][0]["reason"], "followPlacementMissing");
    let before_bad = call("get_scene", "GET", "scene", json!({}), 200);
    let on_target = json!({"kind":"camera_follow","id":"track","placementId":"actor","startFrame":0,"endFrame":3,"offsetM":[0,1,0],"lookOffsetM":[0,1,0]});
    call("upsert_beat", "POST", "cuts/close/beats", json!({"cut_id":"close","beat":on_target}), 422);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before_bad);
    call("undo", "POST", "undo", json!({}), 200);
    call("undo", "POST", "undo", json!({}), 200);
    assert_eq!(call("list_beats", "GET", "cuts/close/beats", json!({"id":"close"}), 200)["beats"], beats_before);

    // T-058, T-056 and F-033 contracts; `overrides/bulk` must not be taken for a placement id.
    let before = call("get_scene", "GET", "scene", json!({}), 200);
    let args = json!({"id":"wide","placement_ids":["actor","partner"],"anchor":"end","visible":false});
    let bulk = call("apply_cut_overrides", "PUT", "cuts/wide/overrides/bulk", args, 200);
    assert_eq!(bulk["placementIds"], json!(["actor", "partner"]));
    assert!(call("get_scene", "GET", "scene", json!({}), 200)["scene"]["placements"]["bulk"].is_null());
    let after_bulk = call("get_scene", "GET", "scene", json!({}), 200);
    call("apply_cut_overrides", "PUT", "cuts/wide/overrides/bulk", json!({"id":"wide","placement_ids":["actor","ghost"],"visible":false}), 404);
    call("undo", "POST", "undo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);
    call("redo", "POST", "redo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), after_bulk);
    call("undo", "POST", "undo", json!({}), 200);
    let faced = call("face_placement", "POST", "placements/partner/face", json!({"id":"partner","scope":"base","point":[5,0,0]}), 200);
    assert_eq!(faced["placementId"], "partner");
    call("face_placement", "POST", "placements/partner/face", json!({"id":"partner","scope":"base","point":[2,9,0]}), 400);
    call("undo", "POST", "undo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);
    // A placement named `bulk` still takes a single override (REST resolves the shadowed path by the missing selection).
    call("clone_placement", "POST", "placements/actor/clone", json!({"id":"actor","new_id":"bulk"}), 200);
    call(
        "set_cut_override",
        "PUT",
        "cuts/wide/overrides/bulk",
        json!({"id":"wide","placement_id":"bulk","anchor":"end","visible":false,"placement_ids":null,"group_id":null}),
        200,
    );
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200)["scene"]["cuts"][0]["end"]["placements"]["bulk"], json!({"visible":false}));
    call("undo", "POST", "undo", json!({}), 200);
    call("undo", "POST", "undo", json!({}), 200);

    call("frame_cut", "POST", "cuts/wide/frame", json!({"id":"wide","targets":[]}), 400);
    call("frame_cut", "POST", "cuts/wide/frame", json!({"id":"wide","frame":0,"targets":[{"placement_id":"actor","screen_u":0.5,"screen_v":0.5}]}), 400);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);
    for (width, height) in [(336, 144), (144, 256), (160, 90)] {
        let args = json!({"id":"wide","anchor":"end","targets":[{"placement_id":"actor","screen_u":0.5,"screen_v":0.5}],"width":width,"height":height});
        let r = call("frame_cut", "POST", "cuts/wide/frame", args, 200);
        assert!(r["diagnostics"]["residuals"][0]["error"].as_f64().unwrap() < 0.02, "{r}");
        assert_eq!(r["diagnostics"]["marginViolations"], json!([]));
        let capture = call("capture_still", "POST", "capture/still", json!({"cut_id":"wide","anchor":"end","width":width,"height":height,"overlay":true}), 200);
        super::capture::check_file(&capture);
        call("undo", "POST", "undo", json!({}), 200);
        assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);
    }
    // Against real renders: the solved camera puts the actor's silhouette centre where asked, and a fresh report agrees.
    let ask = json!({"id":"wide","anchor":"end","targets":[{"placement_id":"actor","screen_u":0.4,"screen_v":0.5}],"width":160,"height":90});
    let framed = call("frame_cut", "POST", "cuts/wide/frame", ask, 200);
    let fit = &framed["diagnostics"]["residuals"][0];
    assert!(fit["error"].as_f64().is_some_and(|e| e < 0.02), "{framed}");
    assert!(framed["diagnostics"]["rounds"].as_u64().unwrap() < 4, "converges within a pixel: {framed}");
    let report = call(
        "frame_report",
        "POST",
        "capture/frame-report",
        json!({"cut_id":"wide","anchor":"end","width":160,"height":90,"include_body_landmarks":true}),
        200,
    );
    let actor = report["placements"].as_array().unwrap().iter().find(|p| p["id"] == "actor").unwrap();
    assert_eq!(actor["screen"], fit["screen"]);
    assert!(actor["landmarks"].get("forearm.L").is_some());
    // The upgraded fixture has a head landmark for POV framing.
    let pov = json!({"id":"wide","pov_placement_id":"partner","targets":[{"placement_id":"actor","screen_u":0.5,"screen_v":0.5}],"width":160,"height":90});
    let solved = call("get_scene", "GET", "scene", json!({}), 200);
    assert_eq!(solved["activeCamera"], before["activeCamera"]);
    call("frame_cut", "POST", "cuts/wide/frame", pov, 200);
    call("undo", "POST", "undo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), solved);
    call("undo", "POST", "undo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);

    call("redo", "POST", "redo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), solved);
    call("undo", "POST", "undo", json!({}), 200);
}
