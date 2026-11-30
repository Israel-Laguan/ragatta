//! MCP over streamable HTTP: handshake + tools/list, token enforcement, remote-bind guard.
//! Needs no GPU work and no gitignored models (test library only).

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const DUMMY_TOKEN: &str = "test-only-dummy-token";

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command(d: &std::path::Path, addr: &str) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ragatta-api"));
    c.current_dir(ROOT)
        .args(["--mcp-http", addr, "--software", "--library", "assets/test/test-library.json", "--out-dir"])
        .arg(d)
        .arg("--blob-dir")
        .arg(d.join("blobs"))
        .env_remove("RAGATTA_MCP_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    c
}

/// Starts the server and returns it with its bound `host:port`, parsed from the stderr banner.
fn start(d: &std::path::Path, token: Option<&str>) -> (Server, String) {
    let mut c = command(d, "127.0.0.1:0");
    if let Some(t) = token {
        c.env("RAGATTA_MCP_TOKEN", t);
    }
    let mut child = c.spawn().unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    err.read_line(&mut line).unwrap();
    let addr = line.split("http://").nth(1).and_then(|s| s.split("/mcp").next()).unwrap_or_else(|| panic!("no banner: {line}")).to_string();
    assert!(!line.contains(DUMMY_TOKEN), "banner must not print the token");
    (Server(child), addr)
}

/// POST JSON-RPC to /mcp. Returns (status, Mcp-Session-Id header, raw body).
fn post(addr: &str, session: Option<&str>, bearer: Option<&str>, body: Value) -> (u16, Option<String>, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    let body = body.to_string();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(id) = session {
        head += &format!("Mcp-Session-Id: {id}\r\n");
    }
    if let Some(t) = bearer {
        head += &format!("Authorization: Bearer {t}\r\n");
    }
    write!(s, "{head}\r\n{body}").unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).unwrap();
    let status = resp[9..12].parse().unwrap();
    let (head, payload) = resp.split_once("\r\n\r\n").unwrap();
    let sid = head.lines().find_map(|l| l.to_ascii_lowercase().starts_with("mcp-session-id:").then(|| l.split_once(':').unwrap().1.trim().to_string()));
    (status, sid, payload.to_string())
}

fn initialize() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"0"}}})
}

#[test]
fn http_handshake_and_tools_list() {
    let d = tempfile::tempdir().unwrap();
    let (_srv, addr) = start(d.path(), None);
    let (status, sid, body) = post(&addr, None, None, initialize());
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("serverInfo"), "{body}");
    let sid = sid.expect("session id");
    let (status, ..) = post(&addr, Some(&sid), None, json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    assert_eq!(status, 202);
    let (status, _, body) = post(&addr, Some(&sid), None, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("capture_photo") && body.contains("render_sequence"), "{body}");
}

#[test]
fn token_is_enforced_when_set() {
    let d = tempfile::tempdir().unwrap();
    let (_srv, addr) = start(d.path(), Some(DUMMY_TOKEN));
    assert_eq!(post(&addr, None, None, initialize()).0, 401);
    assert_eq!(post(&addr, None, Some("wrong"), initialize()).0, 401);
    assert_eq!(post(&addr, None, Some(DUMMY_TOKEN), initialize()).0, 200);
}

#[test]
fn non_loopback_bind_needs_flag_and_token() {
    let d = tempfile::tempdir().unwrap();
    let refused = |c: &mut Command| !c.output().unwrap().status.success();
    assert!(refused(&mut command(d.path(), "0.0.0.0:0")), "no flag, no token");
    assert!(refused(command(d.path(), "0.0.0.0:0").arg("--allow-remote")), "flag without token");
    assert!(refused(command(d.path(), "0.0.0.0:0").env("RAGATTA_MCP_TOKEN", DUMMY_TOKEN)), "token without flag");
}
