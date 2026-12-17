use super::stdio::Client;
use ragatta_capture::blob::sha256_hex;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn capture(client: &mut Client) -> String {
    let args = json!({"cut_id":"wide","frame":0,"width":160,"height":96,"pass":"mask","path_only":true});
    let shot = client.call("capture_still", args);
    assert_eq!(shot["warnings"], json!([]));
    let hash = sha256_hex(&std::fs::read(shot["path"].as_str().unwrap()).unwrap());
    assert_eq!(shot["sha256"], hash);
    hash
}

fn session_run(check_pixels: bool) -> (Value, Option<String>) {
    let root = tempfile::tempdir().unwrap();
    let sessions = root.path().join("sessions");
    let mut editor = Client::new(&root.path().join("editor"), &sessions);
    let mut watcher = Client::new(&root.path().join("watcher"), &sessions);
    let session = json!({"name":"live"});
    editor.call("load_scene", json!({"path":"docs/schemas/storyboard.example.json"}));
    editor.call("save_session", session.clone());
    watcher.call("open_session", session);
    let baseline = watcher.call("get_scene", json!({}));
    let mut expected_baseline = editor.call("get_scene", json!({}));
    let first_cut = expected_baseline["scene"]["cuts"].as_array().unwrap().iter().min_by_key(|cut| cut["order"].as_u64().unwrap()).unwrap();
    let first_cut_id = first_cut["id"].clone();
    let first_cut_camera = first_cut["start"]["camera"].clone();
    expected_baseline["activeCutId"] = first_cut_id.clone();
    expected_baseline["activeCamera"] = first_cut_camera;
    expected_baseline["scene"]["selectedCutId"] = first_cut_id;
    assert_eq!(baseline, expected_baseline);
    assert_eq!(baseline["scene"]["placements"]["actor"]["visible"], true);
    let original = check_pixels.then(|| capture(&mut watcher));

    // Let the editor autosave. The watcher must reload without a second open.
    editor.call("update_placement", json!({"id":"actor","visible":false}));
    let expected = editor.call("get_scene", json!({}));
    assert_eq!(expected["scene"]["placements"]["actor"]["visible"], false);
    let expected_scene: ragatta_core::SceneDoc = serde_json::from_value(expected["scene"].clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let observed = watcher.call_until("get_scene", json!({}), deadline);
        let saved = ragatta_core::load_scene_file(&sessions.join("live.json")).unwrap();
        if observed["scene"]["placements"]["actor"]["visible"] == false {
            assert_eq!(saved, expected_scene);
            assert_eq!(observed, expected);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(Instant::now() < deadline, "watcher did not converge: disk={saved:?}, watcher={observed}, editor={expected}");
    }
    assert_eq!(watcher.call("list_sessions", json!({}))["current"], "live");
    let Some(original) = original else { return (expected, None) };
    let hash = capture(&mut watcher);
    assert_ne!(hash, original, "the edited placement must affect the pixels");
    assert_eq!(hash, capture(&mut editor));
    eprintln!("Reloaded live session, llvmpipe SHA-256 {hash}");
    (expected, Some(hash))
}

#[test]
fn mcp_session_watcher_reloads() {
    session_run(false);
}

#[test]
#[ignore = "explicit local llvmpipe verification with two cold pairs of API processes"]
fn mcp_session_watcher_cold_runs() {
    assert_eq!(session_run(true), session_run(true));
}
