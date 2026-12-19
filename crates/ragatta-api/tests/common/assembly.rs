//! Character assemblies (T-069) over every transport: provenance and licence rejection, per-placement choices, the editable allowlist.
use serde_json::{Value, json};

fn comp(license: &str) -> Value {
    json!({"kind":"node","node":"Body","provenance":{"author":"A","sourceUrl":"https://example.org","version":"1","license":license}})
}

pub fn run(mut call: impl FnMut(&str, &str, &str, Value, u16) -> Value) {
    let asset = call("get_scene", "GET", "scene", json!({}), 200)["scene"]["placements"]["actor"]["assetId"].as_str().unwrap().to_string();
    let assembly = |license: &str| json!({"skeleton":"rig","slots":{"top":{"variants":{"jacket":comp(license),"shirt":comp("CC0-1.0")}}}});
    let before = call("get_scene", "GET", "scene", json!({}), 200);
    let path = format!("assets/{asset}/assembly");
    let bad = call("upsert_assembly", "PUT", &path, json!({"id":asset,"assembly":assembly("PENDING-VERIFICATION")}), 422);
    assert!(bad["detail"]["message"].as_str().unwrap().contains("allowlist"), "{bad}");
    call("upsert_assembly", "PUT", &path, json!({"id":asset,"assembly":{"skeleton":"rig"}}), 400);
    assert_eq!(call("get_scene", "GET", "scene", json!({}), 200), before, "a rejected assembly changes nothing");

    call("set_license_allowlist", "PUT", "license-allowlist", json!({"licenses":["MIT","CC0-1.0"]}), 200);
    call("upsert_assembly", "PUT", &path, json!({"id":asset,"assembly":assembly("MIT")}), 200);
    call("set_license_allowlist", "PUT", "license-allowlist", json!({"licenses":[" "]}), 422);

    call("set_assembly_choice", "PUT", "placements/actor/assembly", json!({"id":"actor","slot":"top","variant":"shirt"}), 200);
    call("set_assembly_choice", "PUT", "placements/actor/assembly", json!({"id":"actor","slot":"top","variant":"nope"}), 422);
    let scene = call("get_scene", "GET", "scene", json!({}), 200);
    assert_eq!(scene["scene"]["placements"]["actor"]["assemblyChoices"]["top"], "shirt");
    assert_eq!(scene["scene"]["placements"]["partner"]["assemblyChoices"], Value::Null, "choices are per placement");
}
