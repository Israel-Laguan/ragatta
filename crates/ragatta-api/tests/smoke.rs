//! End-to-end over REST and MCP stdio: load the example manifest, move the Photo-Mode camera,
//! capture twice, and require byte-identical PNGs (llvmpipe).

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The CC-BY test model is not committed (see .gitignore); render tests skip without it.
fn skip_without_assets() -> bool {
    let missing = !std::path::Path::new(ROOT).join("input/source/HumanModels.glb").exists();
    if missing {
        eprintln!("SKIP: input/source/HumanModels.glb is not present");
    }
    missing
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn(out_dir: &std::path::Path, mode: &[&str]) -> Server {
    Server(
        Command::new(env!("CARGO_BIN_EXE_ragatta-api"))
            .current_dir(ROOT)
            .args(mode)
            .args(["--software", "--out-dir"])
            .arg(out_dir)
            .arg("--blob-dir")
            .arg(out_dir.join("blobs"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    )
}

/// Minimal HTTP/1.1 client (Connection: close) so tests need no HTTP crate.
fn http(addr: &str, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    http_raw(addr, method, path, &body)
}

fn http_raw(addr: &str, method: &str, path: &str, body: &str) -> (u16, Value) {
    let mut s = TcpStream::connect(addr).unwrap();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).unwrap();
    let status = resp[9..12].parse().unwrap();
    let (head, payload) = resp.split_once("\r\n\r\n").unwrap();
    // axum may use chunked encoding; strip chunk framing if present.
    let payload = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        payload.lines().skip(1).step_by(2).collect::<String>()
    } else {
        payload.to_string()
    };
    (status, serde_json::from_str(&payload).unwrap_or(Value::String(payload)))
}

#[test]
fn rest_load_move_capture_deterministic() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0"]);
    let mut err = BufReader::new(srv.0.stderr.take().unwrap());
    let mut line = String::new();
    err.read_line(&mut line).unwrap();
    let Some(addr) = line.trim().strip_prefix("ragatta-api REST listening on http://").map(str::to_owned) else {
        panic!("unexpected startup output: {line}");
    };

    let (st, v) = http(&addr, "POST", "/api/v1/scene/load", Some(json!({ "path": "docs/schemas/scene-manifest.example.json" })));
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["missingAssets"], json!([]));
    let (st, v) = http(&addr, "GET", "/api/v1/assets", None);
    // 3 M1 assets + ENV-BOX + FX-SPRITE + 3 Sketchfab assets (see assets/library.json)
    assert_eq!((st, v["assets"].as_array().unwrap().len()), (200, 8));
    let (st, _) = http(&addr, "POST", "/api/v1/cuts/CUT-02/activate", Some(json!({ "anchor": "start" })));
    assert_eq!(st, 200);
    let cam = json!({ "pos": [-2.42, 1.24, 3.05], "target": [-2.6, 1.0, -1.6], "focal_length_mm": 85, "roll_deg": 0, "render_pass": "pbr" });
    let (st, v) = http(&addr, "PUT", "/api/v1/camera", Some(cam));
    assert_eq!(st, 200, "{v}");
    assert!((v["verticalFovDeg"].as_f64().unwrap() - 16.07).abs() < 0.05);

    let shot = |name: &str| http(&addr, "POST", "/api/v1/capture/photo", Some(json!({ "width": 320, "height": 180, "out_path": name })));
    let (st, a) = shot("a.png");
    if st == 500 && a.to_string().contains("render engine unavailable") {
        eprintln!("SKIP: no Vulkan adapter: {a}");
        return;
    }
    assert_eq!(st, 200, "{a}");
    let (_, b) = shot("b.png");
    assert_eq!(a["sha256"], b["sha256"]);
    assert!(d.path().join("a.png").exists());

    // Agent edits go through the same Diff pipe; moving a placement changes the photo.
    let (st, _) = http(&addr, "PATCH", "/api/v1/placements/pl_subject", Some(json!({ "transform": { "pos": [-2.0, 0.0, -1.6] } })));
    assert_eq!(st, 200);
    let (_, c) = shot("c.png");
    assert_ne!(a["sha256"], c["sha256"]);

    // Trust boundaries: confined output paths, validated camera, unknown pass, unknown ids.
    assert_eq!(shot("../escape.png").0, 400);
    assert_eq!(http(&addr, "PUT", "/api/v1/camera", Some(json!({ "pos": [0,1,0], "target": [0,1,0] }))).0, 422);
    assert_eq!(http(&addr, "POST", "/api/v1/capture/photo", Some(json!({ "pass": "bogus" }))).0, 400);
    assert_eq!(http(&addr, "DELETE", "/api/v1/placements/nope", None).0, 404);
    assert_eq!(http(&addr, "POST", "/api/v1/placements", Some(json!({ "id": "x" }))).0, 400);

    let (st, v) = http(
        &addr,
        "POST",
        "/api/v1/assets/import",
        Some(json!({
        "path": "input/source/HumanModels.glb", "id": "CHAR-IMPORTED", "kind": "Character", "source_node": "Man (Rig)", "unit_scale": 0.5 })),
    );
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["asset"]["contentHash"].as_str().unwrap().len(), 64);
    assert_eq!(v["asset"]["instancingMode"], "CloneSkinned");
    assert!(v["asset"]["materialSlots"]["Skin"].is_string());
    assert!(std::path::Path::new(v["asset"]["sourceUri"].as_str().unwrap()).starts_with(d.path().join("blobs")));
    assert_eq!(http(&addr, "POST", "/api/v1/placements", Some(json!({ "id": "pl_imp", "asset_id": "CHAR-IMPORTED" }))).0, 200);
    assert_eq!(http(&addr, "POST", "/api/v1/assets/import", Some(json!({ "path": "README.md" }))).0, 400);

    let (st, r) = http(&addr, "GET", "/api/v1/system/resources", None);
    assert_eq!(st, 200);
    assert!(r["ram_total_mb"].as_u64().unwrap() > 0);
    assert!(r["pressure_level"].is_string());
}

#[test]
fn mcp_stdio_lists_tools_and_captures() {
    if skip_without_assets() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let mut srv = spawn(d.path(), &["--mcp-stdio", "--scene", "docs/schemas/scene-manifest.example.json"]);
    let mut stdin = srv.0.stdin.take().unwrap();
    let mut stdout = BufReader::new(srv.0.stdout.take().unwrap());
    let mut send = |msg: Value| writeln!(stdin, "{msg}").unwrap();
    let mut recv = |id: u64| loop {
        let mut line = String::new();
        assert!(stdout.read_line(&mut line).unwrap() > 0, "server closed stdout");
        let v: Value = serde_json::from_str(&line).unwrap();
        if v["id"] == id {
            return v;
        }
    };
    send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "smoke", "version": "0" } } }));
    assert!(recv(1)["result"]["serverInfo"].is_object());
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let tools = recv(2);
    let names: Vec<&str> = tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for t in [
        "list_assets",
        "import_asset",
        "inspect_asset",
        "snap_to_ground",
        "export_scene",
        "get_scene",
        "get_scene_summary",
        "inspect_scene",
        "load_scene",
        "add_placement",
        "update_placement",
        "update_placements",
        "remove_placement",
        "remove_placements",
        "list_groups",
        "upsert_group",
        "remove_group",
        "list_actions",
        "upsert_action",
        "remove_action",
        "set_camera",
        "switch_cut",
        "set_cut_override",
        "list_cuts",
        "inspect_cut",
        "clone_cut",
        "patch_cut",
        "upsert_pose",
        "list_sessions",
        "open_session",
        "new_session",
        "save_session",
        "duplicate_session",
        "save_camera_to_cut",
        "capture_photo",
        "frame_report",
        "frame_cut",
        "face_placement",
        "apply_cut_overrides",
        "get_resource_status",
    ] {
        assert!(names.contains(&t), "missing tool {t}: {names:?}");
    }
    let call = |id: u64, name: &str, args: Value| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } });
    send(call(3, "set_camera", json!({ "pos": [-2.42, 1.24, 3.05], "target": [-2.6, 1.18, -1.6], "focal_length_mm": 85, "render_pass": "pbr" })));
    assert_eq!(recv(3)["result"]["isError"], false);
    send(call(4, "capture_photo", json!({ "width": 256, "height": 144, "out_path": "mcp.png" })));
    let r = recv(4);
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    if text.contains("render engine unavailable") {
        eprintln!("SKIP: no Vulkan adapter");
        return;
    }
    assert_eq!(r["result"]["isError"], false, "{text}");
    let result: Value = serde_json::from_str(text).unwrap();
    assert_eq!(result["sha256"].as_str().unwrap().len(), 64);
    assert!(d.path().join("mcp.png").exists());
}

/// Groups over REST: no glTF assets needed (the inline scene's placements have no model to load).
#[test]
fn rest_groups_routes() {
    let d = tempfile::tempdir().unwrap();
    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0"]);
    let mut err = BufReader::new(srv.0.stderr.take().unwrap());
    let mut line = String::new();
    err.read_line(&mut line).unwrap();
    let addr = line.trim().strip_prefix("ragatta-api REST listening on http://").map(str::to_owned).unwrap_or_else(|| panic!("startup: {line}"));
    let place = |id: &str| json!({ "id": id, "assetId": "A", "transform": { "pos": [1, 0, 0], "rot": [0, 0, 0], "scale": [1, 1, 1] } });
    let scene = json!({ "schemaVersion": 1, "id": "S", "name": "s", "placements": { "p1": place("p1"), "p2": place("p2") } });
    assert_eq!(http(&addr, "POST", "/api/v1/scene/load", Some(json!({ "scene": scene }))).0, 200);

    let (st, v) = http(&addr, "PUT", "/api/v1/groups/g", Some(json!({ "transform": { "pos": [10, 0, 0] }, "members": ["p1", "p2"] })));
    assert_eq!((st, v["groups"][0]["members"].clone()), (200, json!(["p1", "p2"])), "{v}");
    assert_eq!(http(&addr, "GET", "/api/v1/groups", None).1["groups"][0]["id"], "g");
    // An unknown member is a 404 and changes nothing.
    assert_eq!(http(&addr, "PUT", "/api/v1/groups/g", Some(json!({ "members": ["p1", "nope"] }))).0, 404);
    assert_eq!(http(&addr, "GET", "/api/v1/groups", None).1["groups"][0]["members"], json!(["p1", "p2"]));
    // Several placements removed at once: all or nothing.
    assert_eq!(http(&addr, "DELETE", "/api/v1/placements", Some(json!({ "ids": ["p1", "nope"] }))).0, 404);
    assert_eq!(http(&addr, "DELETE", "/api/v1/placements", Some(json!({ "ids": ["p1", "p1"] }))).0, 200, "duplicate ids count once");
    // DELETE with a body.
    assert_eq!(http(&addr, "DELETE", "/api/v1/groups/g", Some(json!({ "delete_members": true }))).0, 200);
    let (_, v) = http(&addr, "GET", "/api/v1/scene", None);
    assert_eq!(v["scene"]["placements"].as_object().unwrap().len(), 0, "p2 went with the group");
    assert_eq!(http(&addr, "DELETE", "/api/v1/groups/g", Some(json!({}))).0, 404);
    assert_eq!(http(&addr, "PUT", "/api/v1/groups/g2", Some(json!({}))).0, 200, "an empty request creates an empty group");
    assert_eq!(http(&addr, "DELETE", "/api/v1/groups/g2", Some(json!({}))).0, 200, "an empty object takes the defaults");
}

/// The group tools over MCP stdio (snake_case arguments, flattened ids), no glTF assets needed.
#[test]
fn mcp_group_tools() {
    let d = tempfile::tempdir().unwrap();
    let mut srv = spawn(d.path(), &["--mcp-stdio"]);
    let mut stdin = srv.0.stdin.take().unwrap();
    let mut stdout = BufReader::new(srv.0.stdout.take().unwrap());
    let mut send = |msg: Value| writeln!(stdin, "{msg}").unwrap();
    let mut recv = |id: u64| loop {
        let mut line = String::new();
        assert!(stdout.read_line(&mut line).unwrap() > 0, "server closed stdout");
        let v: Value = serde_json::from_str(&line).unwrap();
        if v["id"] == id {
            return v;
        }
    };
    send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "smoke", "version": "0" } } }));
    recv(1);
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let mut n = 1;
    let mut call = |name: &str, args: Value| {
        n += 1;
        send(json!({ "jsonrpc": "2.0", "id": n, "method": "tools/call", "params": { "name": name, "arguments": args } }));
        let r = recv(n);
        let text = r["result"]["content"][0]["text"].as_str().unwrap().to_owned();
        (r["result"]["isError"] == true, serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)))
    };
    let place = |id: &str| json!({ "id": id, "assetId": "A", "transform": { "pos": [1, 0, 0], "rot": [0, 0, 0], "scale": [1, 1, 1] } });
    let scene = json!({ "schemaVersion": 1, "id": "S", "name": "s", "placements": { "p1": place("p1"), "p2": place("p2") } });
    assert!(!call("load_scene", json!({ "scene": scene })).0);
    let (err, v) = call("upsert_group", json!({ "id": "g", "transform": { "pos": [10, 0, 0] }, "members": ["p1", "p2"] }));
    assert!(!err, "{v}");
    assert_eq!(v["groups"][0]["members"], json!(["p1", "p2"]));
    assert_eq!(call("list_groups", json!({})).1["groups"][0]["id"], "g");
    assert!(call("remove_placements", json!({ "ids": ["p1", "nope"] })).0, "an unknown id fails the whole call");
    assert!(!call("remove_placements", json!({ "ids": ["p1"] })).0);
    let (err, v) = call("remove_group", json!({ "id": "g", "delete_members": true }));
    assert!(!err && v["deletedMembers"] == true, "{v}");
    assert!(call("remove_group", json!({ "id": "g" })).0, "already gone");
}

/// A scene with placements p1, p2 and a cut `C1` (no glTF assets needed).
fn scene_with_cut() -> Value {
    let place = |id: &str| json!({ "id": id, "assetId": "A", "transform": { "pos": [1, 0, 0], "rot": [0, 0, 0], "scale": [1, 1, 1] } });
    let cam = json!({ "id": "c", "name": "c", "pos": [0, 1, 4], "target": [0, 1, 0], "focalLengthMm": 35 });
    let anchor = json!({ "camera": cam, "placements": {} });
    let cut = json!({ "id": "C1", "order": 1, "name": "c1", "durationFrames": 10, "deterministicSeed": 1, "start": anchor, "end": anchor });
    json!({ "schemaVersion": 1, "id": "S", "name": "s", "placements": { "p1": place("p1"), "p2": place("p2") }, "cuts": [cut] })
}

#[test]
fn rest_m6_cut_and_scene_routes() {
    let d = tempfile::tempdir().unwrap();
    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0"]);
    let mut err = BufReader::new(srv.0.stderr.take().unwrap());
    let mut line = String::new();
    err.read_line(&mut line).unwrap();
    let addr = line.trim().strip_prefix("ragatta-api REST listening on http://").map(str::to_owned).unwrap_or_else(|| panic!("startup: {line}"));
    assert_eq!(http(&addr, "POST", "/api/v1/scene/load", Some(json!({ "scene": scene_with_cut() }))).0, 200);

    let (status, cuts) = http(&addr, "GET", "/api/v1/cuts", None);
    assert_eq!((status, cuts["cuts"][0]["id"].clone()), (200, json!("C1")));
    assert_eq!(http(&addr, "GET", "/api/v1/cuts/C1", None).1["cut"]["id"], "C1");
    assert_eq!(http(&addr, "POST", "/api/v1/cuts/C1/clone", Some(json!({}))).1["cutId"], "C1_1");
    let (status, patched) = http(&addr, "PATCH", "/api/v1/cuts/C1", Some(json!({ "name": "revised" })));
    assert_eq!((status, patched["cut"]["name"].clone()), (200, json!("revised")));
    assert_eq!(http(&addr, "GET", "/api/v1/scene/summary", None).1["counts"]["cuts"], 2);
    let (status, scoped) = http(&addr, "POST", "/api/v1/scene/inspect", Some(json!({ "placement_ids": ["p1"], "cut_ids": ["C1"] })));
    assert_eq!(status, 200, "{scoped}");
    assert_eq!((scoped["placements"].as_array().unwrap().len(), scoped["cuts"].as_array().unwrap().len()), (1, 1));

    let before = http(&addr, "GET", "/api/v1/scene", None).1["scene"]["placements"].clone();
    let (status, updated) = http(
        &addr,
        "PATCH",
        "/api/v1/placements",
        Some(json!({ "updates": [
        { "id": "p1", "transform": { "pos": [2, 0, 0] } }, { "id": "p2", "visible": false }
    ] })),
    );
    assert_eq!((status, updated["placements"].as_array().unwrap().len()), (200, 2));
    assert_eq!(http(&addr, "POST", "/api/v1/undo", None).1["changed"], true);
    assert_eq!(http(&addr, "GET", "/api/v1/scene", None).1["scene"]["placements"], before);
    let (status, _) = http(
        &addr,
        "PATCH",
        "/api/v1/placements",
        Some(json!({ "updates": [
        { "id": "p1", "visible": false }, { "id": "missing", "visible": false }
    ] })),
    );
    assert_eq!(status, 404);
    assert_eq!(http(&addr, "GET", "/api/v1/scene", None).1["scene"]["placements"], before);
}

/// T-053 over REST: set merges into the anchor's override, clear removes it, bad input is rejected.
#[test]
fn rest_cut_override_route() {
    let d = tempfile::tempdir().unwrap();
    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0"]);
    let mut err = BufReader::new(srv.0.stderr.take().unwrap());
    let mut line = String::new();
    err.read_line(&mut line).unwrap();
    let addr = line.trim().strip_prefix("ragatta-api REST listening on http://").map(str::to_owned).unwrap_or_else(|| panic!("startup: {line}"));
    assert_eq!(http(&addr, "POST", "/api/v1/scene/load", Some(json!({ "scene": scene_with_cut() }))).0, 200);
    let end = |addr: &str| http(addr, "GET", "/api/v1/scene", None).1["scene"]["cuts"][0]["end"]["placements"].clone();

    let url = "/api/v1/cuts/C1/overrides/p1";
    let (st, v) = http(&addr, "PUT", url, Some(json!({ "anchor": "end", "visible": false })));
    assert_eq!((st, v["override"].clone()), (200, json!({ "visible": false })), "{v}");
    let (st, v) = http(&addr, "PUT", url, Some(json!({ "anchor": "end", "transform": { "pos": [3, 0, 0] } })));
    assert_eq!(st, 200, "{v}");
    assert_eq!(end(&addr)["p1"]["visible"], false, "the earlier field is kept");
    assert_eq!(end(&addr)["p1"]["transform"]["pos"], json!([3.0, 0.0, 0.0]));
    assert_eq!(http(&addr, "GET", "/api/v1/scene", None).1["scene"]["cuts"][0]["start"]["placements"], json!({}), "start is untouched");
    let (st, v) = http(&addr, "PUT", url, Some(json!({ "anchor": "end", "unset": ["transform"] })));
    assert_eq!((st, v["override"].clone()), (200, json!({ "visible": false })), "{v}");
    let (st, v) = http(&addr, "PUT", url, Some(json!({ "anchor": "end", "anim_time_sec": 0.5 })));
    assert!((400..500).contains(&st), "a sample needs a playing clip: {st} {v}");
    assert_eq!(end(&addr)["p1"], json!({ "visible": false }), "the rejected sample changes nothing");

    assert_eq!(http(&addr, "PUT", url, Some(json!({ "anchor": "end" }))).0, 400, "nothing to set");
    assert_eq!(http(&addr, "PUT", "/api/v1/cuts/C1/overrides/nope", Some(json!({ "visible": true }))).0, 404);
    assert_eq!(http(&addr, "PUT", "/api/v1/cuts/NOPE/overrides/p1", Some(json!({ "visible": true }))).0, 404);
    assert_eq!(http(&addr, "PUT", url, Some(json!({ "anchor": "middle", "visible": true }))).0, 400);

    let (st, v) = http(&addr, "PUT", url, Some(json!({ "anchor": "end", "clear": true })));
    assert_eq!((st, v["override"].clone()), (200, Value::Null), "{v}");
    assert_eq!(end(&addr), json!({}));
}

/// T-053 over MCP stdio (snake_case arguments, the cut id as `id`).
#[test]
fn mcp_cut_override_tool() {
    let d = tempfile::tempdir().unwrap();
    let mut srv = spawn(d.path(), &["--mcp-stdio"]);
    let mut stdin = srv.0.stdin.take().unwrap();
    let mut stdout = BufReader::new(srv.0.stdout.take().unwrap());
    let mut send = |msg: Value| writeln!(stdin, "{msg}").unwrap();
    let mut recv = |id: u64| loop {
        let mut line = String::new();
        assert!(stdout.read_line(&mut line).unwrap() > 0, "server closed stdout");
        let v: Value = serde_json::from_str(&line).unwrap();
        if v["id"] == id {
            return v;
        }
    };
    send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "smoke", "version": "0" } } }));
    recv(1);
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let mut n = 1;
    let mut call = |name: &str, args: Value| {
        n += 1;
        send(json!({ "jsonrpc": "2.0", "id": n, "method": "tools/call", "params": { "name": name, "arguments": args } }));
        let r = recv(n);
        let text = r["result"]["content"][0]["text"].as_str().unwrap().to_owned();
        (r["result"]["isError"] == true, serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)))
    };
    assert!(!call("load_scene", json!({ "scene": scene_with_cut() })).0);
    assert_eq!(call("list_cuts", json!({})).1["cuts"][0]["id"], "C1");
    assert_eq!(call("inspect_cut", json!({ "id": "C1" })).1["cut"]["id"], "C1");
    let (err, clone) = call("clone_cut", json!({ "id": "C1" }));
    assert!(!err && clone["cutId"] == "C1_1", "{clone}");
    let (err, patch) = call("patch_cut", json!({ "id": "C1", "name": "revised" }));
    assert!(!err && patch["cut"]["name"] == "revised", "{patch}");
    assert_eq!(call("get_scene_summary", json!({})).1["counts"]["cuts"], 2);
    let (err, scoped) = call("inspect_scene", json!({ "placement_ids": ["p1"], "cut_ids": ["C1"] }));
    assert!(!err && scoped["placements"].as_array().unwrap().len() == 1 && scoped["cuts"].as_array().unwrap().len() == 1, "{scoped}");
    let (err, edited) = call(
        "update_placements",
        json!({ "updates": [
        { "id": "p1", "transform": { "pos": [2, 0, 0] } },
        { "id": "p2", "visible": false }
    ] }),
    );
    assert!(!err && edited["placements"].as_array().unwrap().len() == 2, "{edited}");
    let (undo_error, undone) = call("undo", json!({}));
    assert!(!undo_error && undone["changed"] == true, "the multi-placement update is one undo step");
    let after_undo = call("get_scene", json!({})).1["scene"]["placements"].clone();
    assert_eq!(after_undo["p1"]["transform"]["pos"], json!([1.0, 0.0, 0.0]));
    assert_eq!(after_undo["p2"]["visible"], true);
    let before_bad_batch = after_undo;
    assert!(
        call(
            "update_placements",
            json!({ "updates": [
        { "id": "p1", "visible": false }, { "id": "missing", "visible": false }
    ] })
        )
        .0,
        "the failed MCP batch is rejected"
    );
    assert_eq!(call("get_scene", json!({})).1["scene"]["placements"], before_bad_batch);
    let (err, v) = call("set_cut_override", json!({ "id": "C1", "placement_id": "p2", "anchor": "start", "pose_or_anim": "wave", "visible": true }));
    assert!(!err && v["override"] == json!({ "visible": true, "poseOrAnim": "wave" }), "{v}");
    let (err, v) = call("set_cut_override", json!({ "id": "C1", "placement_id": "p2", "anchor": "start", "unset": ["pose_or_anim"] }));
    assert!(!err && v["override"] == json!({ "visible": true }), "{v}");
    let (err, v) = call("set_cut_override", json!({ "id": "C1", "placement_id": "p2", "anchor": "start", "pose_or_anim": "wave" }));
    assert!(!err && v["override"] == json!({ "visible": true, "poseOrAnim": "wave" }), "{v}");
    let start = |call: &mut dyn FnMut(&str, Value) -> (bool, Value)| call("get_scene", json!({})).1["scene"]["cuts"][0]["start"]["placements"].clone();
    assert_eq!(start(&mut call)["p2"]["poseOrAnim"], "wave");
    assert!(call("set_cut_override", json!({ "id": "C1", "placement_id": "p2" })).0, "no fields and no clear");
    assert!(!call("set_cut_override", json!({ "id": "C1", "placement_id": "p2", "clear": true })).0);
    assert_eq!(start(&mut call), json!({}));
}

/// T-052 over REST on library assets (CHAR-SKETCHFAB-A has clips; CHAR-STUDENT-A has none). T-065: edits are scene-local,
/// survive `save_session` and a restart, and leave the library (file and in-memory poses) untouched.
#[test]
fn rest_upsert_pose_route() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("sessions");
    let library_file = std::fs::read(std::path::Path::new(ROOT).join("assets/library.json")).unwrap();
    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0", "--sessions-dir", dir.to_str().unwrap()]);
    let addr = rest_addr(&mut srv);
    let library_of = |addr: &str, asset: &str| {
        http(addr, "GET", "/api/v1/assets", None).1["assets"].as_array().unwrap().iter().find(|a| a["id"] == asset).unwrap()["poses"].clone()
    };
    let pose_of = |addr: &str, asset: &str, pose: &str| http(addr, "GET", "/api/v1/scene", None).1["scene"]["poseOverrides"][asset][pose].clone();
    let library_before = library_of(&addr, "CHAR-STUDENT-A");
    assert_eq!(http(&addr, "PUT", "/api/v1/assets/CHAR-STUDENT-A/poses/wave", Some(json!({}))).0, 409, "a pose edit needs an active scene");
    assert_eq!(http(&addr, "POST", "/api/v1/sessions", Some(json!({ "name": "poses" }))).0, 200);

    let url = "/api/v1/assets/CHAR-STUDENT-A/poses/wave";
    let (st, v) = http(&addr, "PUT", url, Some(json!({ "bone_overrides": { "Arm.R": [10, 0, 20], "Head": [0, 30, 0] }, "root_offset": [0, -0.5, 0] })));
    assert_eq!(st, 200, "{v}");
    assert_eq!((v["pose"]["label"].clone(), v["pose"]["boneOverrides"]["Arm.R"].clone()), (json!("wave"), json!([10.0, 0.0, 20.0])));
    // Merge: set one bone, drop another; the root offset and label survive.
    let (st, v) = http(&addr, "PUT", url, Some(json!({ "bone_overrides": { "Arm.R": [15, 0, 20], "Head": null }, "label": "Wave" })));
    assert_eq!(st, 200, "{v}");
    let pose = pose_of(&addr, "CHAR-STUDENT-A", "wave");
    assert_eq!(pose["nodeRotations"]["Arm.R"].as_array().unwrap().len(), 4);
    assert_eq!(pose["nodeRotations"].as_object().unwrap().len(), 1);
    assert_eq!((pose["rootOffset"].clone(), pose["label"].clone()), (json!([0.0, -0.5, 0.0]), json!("Wave")));
    // replace=true starts over.
    let (st, _) = http(&addr, "PUT", url, Some(json!({ "replace": true, "bone_overrides": { "Leg.L": [5, 0, 0] } })));
    let pose = pose_of(&addr, "CHAR-STUDENT-A", "wave");
    assert_eq!(pose["nodeRotations"]["Leg.L"].as_array().unwrap().len(), 4);
    assert_eq!(pose["nodeRotations"].as_object().unwrap().len(), 1);
    assert_eq!((st, pose["rootOffset"].clone()), (200, json!([0.0, 0.0, 0.0])));

    // sourceClip must be one of the asset's clips.
    assert_eq!(http(&addr, "PUT", url, Some(json!({ "source_clip": "walk" }))).0, 422, "CHAR-STUDENT-A has no clips");
    let (st, v) = http(
        &addr,
        "PUT",
        "/api/v1/assets/CHAR-SKETCHFAB-A/poses/stride",
        Some(json!({ "source_clip": "male_Walk", "sample_time_sec": 0.5, "bone_overrides": { "Head": [0, 30, 0] } })),
    );
    assert_eq!((st, v["pose"]["sourceClip"].clone(), v["pose"]["sampleTimeSec"].clone()), (200, json!("male_Walk"), json!(0.5)), "{v}");
    // Edits keep the frozen time, except when the clip changes; replace keeps the label.
    let url = "/api/v1/assets/CHAR-SKETCHFAB-A/poses/stride";
    assert_eq!(http(&addr, "PUT", url, Some(json!({ "label": "Stride" }))).0, 200);
    assert_eq!(pose_of(&addr, "CHAR-SKETCHFAB-A", "stride")["sampleTimeSec"], 0.5, "an unrelated edit keeps the frozen time");
    // T-067: resending the same clip without a time is an unchanged source_clip, so the frozen time stays.
    assert_eq!(http(&addr, "PUT", url, Some(json!({ "source_clip": "male_Walk" }))).0, 200);
    assert_eq!(pose_of(&addr, "CHAR-SKETCHFAB-A", "stride")["sampleTimeSec"], 0.5, "an unchanged source_clip keeps the frozen time");
    assert_eq!(http(&addr, "PUT", url, Some(json!({ "source_clip": "male_Run" }))).0, 200);
    assert!(pose_of(&addr, "CHAR-SKETCHFAB-A", "stride")["sampleTimeSec"].is_null(), "a new clip does not inherit the old time");
    assert_eq!(http(&addr, "PUT", url, Some(json!({ "replace": true }))).0, 200);
    assert_eq!(pose_of(&addr, "CHAR-SKETCHFAB-A", "stride")["label"], "Stride", "replace keeps the label");
    assert_eq!(http(&addr, "PUT", "/api/v1/assets/NOPE/poses/x", Some(json!({}))).0, 404);

    // Editing a library pose id starts from the library pose and shadows it in the scene only.
    let (st, v) = http(&addr, "PUT", "/api/v1/assets/CHAR-STUDENT-A/poses/seated_sketching", Some(json!({ "bone_overrides": { "Head": [0, 5, 0] } })));
    assert_eq!(st, 200, "{v}");
    let library_pose = &library_before["seated_sketching"];
    assert_eq!(v["pose"]["rootOffset"], library_pose["rootOffset"], "the edit merged onto the library pose");
    assert_eq!(library_of(&addr, "CHAR-STUDENT-A"), library_before, "library poses are unchanged");
    let scene_poses = http(&addr, "GET", "/api/v1/scene", None).1["scene"]["poseOverrides"].clone();
    assert_eq!(http(&addr, "PUT", "/api/v1/sessions/poses", None).0, 200);
    drop(srv);

    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0", "--sessions-dir", dir.to_str().unwrap(), "--session", "poses"]);
    let addr = rest_addr(&mut srv);
    assert_eq!(http(&addr, "GET", "/api/v1/scene", None).1["scene"]["poseOverrides"], scene_poses, "pose edits survive save and restart");
    assert_eq!(library_of(&addr, "CHAR-STUDENT-A"), library_before);
    assert!(library_of(&addr, "CHAR-STUDENT-A").get("wave").is_none());
    assert_eq!(std::fs::read(std::path::Path::new(ROOT).join("assets/library.json")).unwrap(), library_file, "the library file is never written");
}

fn rest_addr(srv: &mut Server) -> String {
    let mut err = BufReader::new(srv.0.stderr.take().unwrap());
    let mut line = String::new();
    err.read_line(&mut line).unwrap();
    line.trim().strip_prefix("ragatta-api REST listening on http://").map(str::to_owned).unwrap_or_else(|| panic!("startup: {line}"))
}

/// F-021 over REST, then `--session` opens a saved session at startup (and refuses `--scene` alongside it).
#[test]
fn rest_sessions_round_trip_and_startup_flag() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("sessions");
    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0", "--sessions-dir", dir.to_str().unwrap()]);
    let addr = rest_addr(&mut srv);

    let (bad_status, bad_json) = http_raw(&addr, "POST", "/api/v1/assets/inspect", "{");
    assert_eq!(bad_status, 400);
    assert_eq!(bad_json["error"], "badRequest");
    assert_eq!(http(&addr, "GET", "/api/v1/sessions", None).1["sessions"], json!([]));
    let (st, v) = http(&addr, "POST", "/api/v1/sessions", Some(json!({ "name": "boot" })));
    assert_eq!((st, v["sceneId"].clone()), (200, json!("boot")), "{v}");
    assert_eq!(http(&addr, "POST", "/api/v1/sessions", Some(json!({ "name": "boot" }))).0, 409);
    assert_eq!(http(&addr, "POST", "/api/v1/sessions", Some(json!({ "name": "../x" }))).0, 400);
    let (st, saved) = http(&addr, "PUT", "/api/v1/sessions/boot", None);
    assert_eq!(st, 200, "{saved}");
    let revision = saved["revision"].as_str().unwrap().to_owned();
    assert_eq!(http(&addr, "POST", "/api/v1/sessions/boot/duplicate", Some(json!({ "to": "copy" }))).0, 200);
    assert_eq!(http(&addr, "POST", "/api/v1/sessions/boot/duplicate", Some(json!({ "to": "copy" }))).0, 409);
    assert_eq!(http(&addr, "POST", "/api/v1/sessions/copy/open", Some(json!({"strict":true}))).0, 200);
    let (missing_status, missing_body) = http(&addr, "POST", "/api/v1/sessions/nope/open", None);
    assert_eq!(missing_status, 404, "{missing_body}");
    std::fs::write(dir.join("boot.json"), json!({"schemaVersion":1,"id":"boot","name":"boot","renderWidth":777}).to_string()).unwrap();
    assert_eq!(
        http(&addr, "PUT", "/api/v1/sessions/boot", Some(json!({"revision":revision}))).0,
        409,
        "a stale explicit revision cannot replace the outside edit"
    );
    let (_, v) = http(&addr, "GET", "/api/v1/sessions", None);
    assert_eq!((v["sessions"].clone(), v["current"].clone()), (json!(["boot", "copy"]), json!("copy")));
    assert!(v["revisions"]["copy"].as_str().is_some());
    drop(srv);

    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0", "--sessions-dir", dir.to_str().unwrap(), "--session", "boot"]);
    let addr = rest_addr(&mut srv);
    assert_eq!(http(&addr, "GET", "/api/v1/scene", None).1["scene"]["id"], "boot");
    drop(srv);

    let out = Command::new(env!("CARGO_BIN_EXE_ragatta-api"))
        .current_dir(ROOT)
        .args(["--rest", "127.0.0.1:0", "--session", "boot", "--scene", "x.json"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "--session and --scene together are refused");
}

/// F-021 over MCP stdio: the same tools, snake_case arguments.
#[test]
fn mcp_session_tools() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("sessions");
    let mut srv = spawn(d.path(), &["--mcp-stdio", "--sessions-dir", dir.to_str().unwrap()]);
    let mut stdin = srv.0.stdin.take().unwrap();
    let mut stdout = BufReader::new(srv.0.stdout.take().unwrap());
    let mut send = |msg: Value| writeln!(stdin, "{msg}").unwrap();
    let mut recv = |id: u64| loop {
        let mut line = String::new();
        assert!(stdout.read_line(&mut line).unwrap() > 0, "server closed stdout");
        let v: Value = serde_json::from_str(&line).unwrap();
        if v["id"] == id {
            return v;
        }
    };
    send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "smoke", "version": "0" } } }));
    recv(1);
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let mut n = 1;
    let mut call = |name: &str, args: Value| {
        n += 1;
        send(json!({ "jsonrpc": "2.0", "id": n, "method": "tools/call", "params": { "name": name, "arguments": args } }));
        let r = recv(n);
        let text = r["result"]["content"][0]["text"].as_str().unwrap().to_owned();
        (r["result"]["isError"] == true, serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)))
    };
    assert!(!call("new_session", json!({ "name": "a" })).0);
    assert!(call("new_session", json!({ "name": "a" })).0, "exists");
    assert!(!call("duplicate_session", json!({ "name": "a", "to": "b" })).0);
    assert!(!call("open_session", json!({ "name": "b", "strict": true })).0);
    assert!(call("open_session", json!({ "name": "../a" })).0);
    let (err, saved) = call("save_session", json!({ "name": "b" }));
    assert!(!err && saved["revision"].as_str().is_some());
    let (err, v) = call("list_sessions", json!({}));
    assert!(!err && v["sessions"] == json!(["a", "b"]) && v["current"] == "b" && v["revisions"]["b"].as_str().is_some(), "{v}");
}

/// Polls `f` for up to 5 s (autosave waits ~1 s, the watcher polls at 2 Hz).
fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..50 {
        if f() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("timed out waiting for {what}");
}

/// F-022 in the real binary: a REST edit is autosaved, and an outside edit of the file reloads into the live scene.
#[test]
fn rest_session_autosaves_and_reloads_outside_edits() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("sessions");
    let file = dir.join("live.json");
    let mut srv = spawn(d.path(), &["--rest", "127.0.0.1:0", "--sessions-dir", dir.to_str().unwrap()]);
    let addr = rest_addr(&mut srv);
    assert_eq!(http(&addr, "POST", "/api/v1/sessions", Some(json!({ "name": "live" }))).0, 200);

    assert_eq!(http(&addr, "PUT", "/api/v1/groups/G1", Some(json!({ "name": "autosaved" }))).0, 200);
    eventually("autosave", || std::fs::read_to_string(&file).unwrap().contains("autosaved"));

    // Another process edits the file (a later mtime, so the test does not depend on timestamp granularity).
    let outside = json!({ "schemaVersion": 1, "id": "live", "name": "live", "renderWidth": 777 }).to_string();
    std::fs::write(&file, &outside).unwrap();
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(10)).unwrap();
    eventually("outside reload", || http(&addr, "GET", "/api/v1/scene", None).1["scene"]["renderWidth"] == 777);
    // Wait out the autosave debounce: a save-back would re-serialize the scene (pretty-printed, with a newline).
    std::thread::sleep(std::time::Duration::from_millis(2500));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside, "the reload is not saved back over the outside edit");
}

#[path = "common/authoring.rs"]
mod authoring;

#[test]
fn rest_authoring() {
    let d = tempfile::tempdir().unwrap();
    let mut srv = spawn(
        d.path(),
        &["--rest", "127.0.0.1:0", "--library", "assets/test/test-library.json", "--sessions-dir", d.path().join("sessions").to_str().unwrap()],
    );
    let addr = rest_addr(&mut srv);
    authoring::run(|name, method, path, mut args, expected| {
        let fields: &[&str] = if matches!(name, "add_placement" | "import_asset" | "upsert_character") {
            &["pose_id", "placement_id"]
        } else {
            &["id", "pose_id", "placement_id"]
        };
        for field in fields {
            args.as_object_mut().unwrap().remove(*field);
        }
        if name == "upsert_beat" {
            args = args["beat"].take();
        }
        if name == "upsert_assembly" {
            args = args["assembly"].take();
        }
        let (status, v) = http(&addr, method, &format!("/api/v1/{path}"), matches!(method, "PUT" | "POST" | "PATCH").then_some(args));
        assert_eq!(status, expected, "{name}: {v}");
        v
    });
}

#[path = "common/stdio.rs"]
mod stdio;
#[path = "common/watcher.rs"]
mod watcher;

#[test]
fn stdio_authoring() {
    let d = tempfile::tempdir().unwrap();
    let mut client = stdio::Client::new(d.path(), &d.path().join("sessions"));
    authoring::mcp(|req| client.rpc(req));
}
