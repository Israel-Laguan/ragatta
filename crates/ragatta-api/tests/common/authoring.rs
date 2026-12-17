//! One script for REST, stdio and Streamable HTTP. Only tracked fixtures are required.
use serde_json::{Value, json};

pub fn run(mut call: impl FnMut(&str, &str, &str, Value, u16) -> Value) {
    let scene: Value = serde_json::from_str(include_str!("../../../../docs/schemas/storyboard.example.json")).unwrap();
    call("load_scene", "POST", "scene/load", json!({"scene":scene}), 200);
    let light = json!({"id":"fill","kind":"point","intensity":2,"colorHex":"#fff","pos":[2,2,0]});
    assert_eq!(call("upsert_light", "PUT", "lights", json!({"light":light}), 200)["lightId"], "fill");
    let mut cut = scene["cuts"][1].clone();
    cut["id"] = json!("extra");
    cut["order"] = json!(3);
    cut["end"]["lights"]["fill"] = json!({"intensity":0.25});
    assert_eq!(call("upsert_cut", "PUT", "cuts", json!({"cut":cut}), 200)["cutId"], "extra");
    let mut bad = cut.clone();
    bad["start"]["lights"]["key"] = json!({"intensity":-1.0});
    call("upsert_cut", "PUT", "cuts", json!({"cut":bad}), 422);
    call("switch_cut", "POST", "cuts/extra/activate", json!({"id":"extra","anchor":"end"}), 200);
    let state = call("get_scene", "GET", "scene", json!({}), 200);
    assert_eq!(state["scene"]["cuts"][2]["start"]["lights"]["key"]["intensity"], 1.0);
    assert_eq!(state["effectiveLights"]["fill"]["intensity"], 0.25);
    assert_eq!(state["scene"]["lights"]["fill"]["intensity"], 2.0);
    let tag = json!({"id":"pin","boneName":"thigh.L","shape":"cube","offset":[0,0,0],"scale":[0.1,0.1,0.1],"colorHex":"#ff0000"});
    let asset = "TEST-RIGGEDFIGURE";
    let mut invalid = tag.clone();
    invalid["shape"] = json!("band");
    call("upsert_bone_tag", "PUT", "assets/bone-tags", json!({"asset_id":asset,"tag":invalid}), 400);
    call("upsert_bone_tag", "PUT", "assets/bone-tags", json!({"asset_id":asset,"tag":tag}), 200);
    call("upsert_pose", "PUT", "assets/TEST-RIGGEDFIGURE/poses/wave", json!({"id":asset,"pose_id":"wave","label":"Wave"}), 200);
    call("set_cut_override", "PUT", "cuts/extra/overrides/actor", json!({"id":"extra","placement_id":"actor","pose_or_anim":"wave"}), 200);
    call("clone_placement", "POST", "placements/actor/clone", json!({"id":"actor","new_id":"copy"}), 200);
    call("clone_placement", "POST", "placements/actor/clone", json!({"id":"actor","new_id":"copy"}), 409);
    assert_eq!(call("undo", "POST", "undo", json!({}), 200)["changed"], true);
    assert!(call("get_scene", "GET", "scene", json!({}), 200)["scene"]["placements"]["copy"].is_null());
    call("redo", "POST", "redo", json!({}), 200);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200)["scene"]["placements"]["copy"]["group"], "stage");
    call("remove_cut", "DELETE", "cuts/extra", json!({"id":"extra"}), 200);
    call("remove_light", "DELETE", "lights/fill", json!({"id":"fill"}), 200);
    call("set_camera", "PUT", "camera", json!({"pos":[0,1,4],"target":[0,1,0],"render_pass":"cel"}), 200);
    let pass = call("set_render_pass", "PUT", "render-pass", json!({"pass":"mask"}), 200);
    assert_eq!(pass["renderPass"], "SemanticMask");
    call("capture_photo", "POST", "capture/photo", json!({"pass":"bad"}), 400);
    for pass in ["pbr", "cel", "depth", "mask"] {
        let args = json!({"pass":pass,"width":64,"height":48,"out_path":format!("{pass}.png")});
        let photo = call("capture_photo", "POST", "capture/photo", args, 200);
        assert_eq!(photo["sha256"].as_str().unwrap().len(), 64);
        assert_eq!(image::image_dimensions(photo["path"].as_str().unwrap()).unwrap(), (64, 48));
    }
    let before = call("get_scene", "GET", "scene", json!({}), 200);
    let sheet = call("export_contact_sheet", "POST", "capture/contact-sheet", json!({"width":64,"height":48}), 200);
    assert_eq!(sheet["cutIds"], json!(["wide", "close"]));
    let html = std::fs::read_to_string(sheet["html"].as_str().unwrap()).unwrap();
    let path = std::path::Path::new(sheet["png"].as_str().unwrap());
    let png = image::open(path).unwrap().to_rgba8();
    assert_eq!(png.dimensions(), (984, 744));
    for (i, id) in ["wide", "close"].iter().enumerate() {
        for (j, anchor) in ["start", "end"].iter().enumerate() {
            let file = format!("{id}-{anchor}-mask.png");
            assert!(html.contains(&format!("src=\"./{file}\"")));
            let frame = image::open(path.with_file_name(file)).unwrap().to_rgba8();
            let cell = image::imageops::crop_imm(&png, 8 + j as u32 * 488, 8 + i as u32 * 368, 480, 360).to_image();
            assert_eq!(cell, image::imageops::thumbnail(&frame, 480, 360));
        }
    }
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before);
}

pub fn mcp(mut rpc: impl FnMut(Value) -> Value) {
    let tools = rpc(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    let tool = tools["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "capture_photo").unwrap();
    assert!(tool["description"].as_str().unwrap().contains("pbr|cel|depth|mask"));
    use ragatta_core::RenderPassMode::*;
    let tags = [PbrLit, CelOutline, Depth, SemanticMask].map(|p| p.tag());
    assert!(tool["inputSchema"].to_string().contains(&format!(r#""enum":{}"#, json!(tags))), "{tool}");
    let mut id = 2;
    run(|name, _, _, args, status| {
        id += 1;
        let response = rpc(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}}));
        let result = &response["result"];
        assert_eq!(result["isError"], status != 200, "{name}: {response}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    });
}
