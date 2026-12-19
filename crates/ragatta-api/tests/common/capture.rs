//! Capture assertions shared by the REST and MCP authoring scripts.
use base64::prelude::{BASE64_STANDARD, Engine as _};
use ragatta_capture::blob::sha256_hex;
use serde_json::{Value, json};

pub(super) fn check_file(metadata: &Value) -> Vec<u8> {
    let bytes = std::fs::read(metadata["path"].as_str().unwrap()).unwrap();
    assert_eq!(metadata["sha256"], sha256_hex(&bytes));
    let image = image::load_from_memory(&bytes).unwrap();
    assert_eq!(metadata["width"], image.width());
    assert_eq!(metadata["height"], image.height());
    bytes
}

pub fn stills(mut call: impl FnMut(&str, &str, &str, Value, u16) -> Value) {
    let before = call("get_scene", "GET", "scene", json!({}), 200);
    assert_eq!(before["activeCutId"], "wide");
    assert_eq!(before["activeAnchor"], "end");
    for (frame, selector) in [(0, json!({"anchor":"start"})), (12, json!({"frame":12})), (23, json!({"anchor":"end"}))] {
        let mut args = json!({"cut_id":"close","pass":"pbr","width":96,"height":64,"out_path":format!("still/{frame}.png")});
        args.as_object_mut().unwrap().extend(selector.as_object().unwrap().clone());
        let still = call("capture_still", "POST", "capture/still", args, 200);
        assert_eq!(still["cutId"], "close");
        assert_eq!(still["frame"], frame);
        assert_eq!(still["pass"], "PbrLit");
        assert_eq!(still["warnings"], json!([]));
        assert_eq!(still["width"], 96);
        assert_eq!(still["height"], 64);
        let bytes = check_file(&still);
        let args = json!({"cut_id":"close","passes":["pbr"],"width":96,"height":64,"from":frame,"to":frame});
        let sequence = call("render_sequence", "POST", "capture/sequence", args, 200);
        assert_eq!(still["sha256"], sequence["frames"][0]["sha256"]);
        assert!(bytes == check_file(&sequence["frames"][0]));
    }
    for bad in [json!({"cut_id":"close","frame":24}), json!({"cut_id":"close","anchor":"end","frame":1}), json!({"cut_id":"close","pass":"bad"})] {
        call("capture_still", "POST", "capture/still", bad, 400);
    }
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);

    let args = json!({"id":"close","placement_id":"actor","pose_or_anim":"unknown"});
    call("set_cut_override", "PUT", "cuts/close/overrides/actor", args, 200);
    let partial = call("capture_still", "POST", "capture/still", json!({"cut_id":"close","width":64,"height":48}), 200);
    assert_eq!(partial["frame"], 0);
    assert_eq!(partial["pass"], before["renderPass"]);
    assert_eq!(partial["warnings"], json!([{"placementId":"actor","assetId":"TEST-RIGGEDFIGURE","reason":"missingPoseOrClip","value":"unknown"}]));
    call("undo", "POST", "undo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);
}

pub fn check_content(result: &Value, preview: bool) -> Value {
    let content = result["content"].as_array().unwrap();
    assert_eq!(content.len(), if preview { 2 } else { 1 });
    assert_eq!(content[0]["type"], "text");
    let metadata: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    if preview {
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["mimeType"], "image/png");
        let png = BASE64_STANDARD.decode(content[1]["data"].as_str().unwrap()).unwrap();
        let thumb = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
        let full = image::load_from_memory(&check_file(&metadata)).unwrap();
        match (full.width(), full.height()) {
            (640, 360) => assert_eq!((thumb.width(), thumb.height()), (512, 288)),
            (360, 640) => assert_eq!((thumb.width(), thumb.height()), (288, 512)),
            _ => assert_eq!((thumb.width(), thumb.height()), (full.width(), full.height())),
        }
        let expected = if full.width().max(full.height()) > 512 { full.thumbnail(512, 512) } else { full };
        assert!(thumb == expected, "preview differs from the saved capture");
    }
    metadata
}

pub fn preview_options(mut call: impl FnMut(&str, Value) -> Value) {
    for (tool, mut args) in [
        ("capture_photo", json!({"width":640,"height":360,"pass":"depth","out_path":"wide.png"})),
        ("capture_still", json!({"cut_id":"wide","width":360,"height":640,"pass":"mask","out_path":"tall.png"})),
    ] {
        let result = call(tool, args.clone());
        assert_eq!(result["isError"], false, "{result}");
        let metadata = check_content(&result, true);
        args["path_only"] = json!(true);
        let result = call(tool, args);
        assert_eq!(result["isError"], false, "{result}");
        assert_eq!(check_content(&result, false), metadata);
        check_file(&metadata);
    }
}
