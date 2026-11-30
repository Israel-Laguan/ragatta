//! MCP over streamable HTTP: handshake + tools/list, token enforcement, remote-bind guard.
//! Needs no GPU work and no gitignored models (test library only).

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const DUMMY_TOKEN: &str = "test-only-dummy-token";
const SHORT_TOKEN: &str = "short";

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

/// The first stderr line containing `needle`, read on a thread so a silent server fails the test after 30 s instead of hanging it.
fn banner(stderr: std::process::ChildStderr, needle: &'static str) -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains(needle) {
                let _ = tx.send(line);
                return;
            }
        }
    });
    rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap_or_else(|_| panic!("no stderr line containing `{needle}` within 30 s"))
}

fn host_port(line: &str) -> String {
    line.split("http://").nth(1).and_then(|s| s.split("/mcp").next()).unwrap_or_else(|| panic!("no address in: {line}")).to_string()
}

/// Starts the server and returns it with its bound `host:port`, parsed from the stderr banner.
fn start(d: &std::path::Path, token: Option<&str>) -> (Server, String) {
    let mut c = command(d, "127.0.0.1:0");
    if let Some(t) = token {
        c.env("RAGATTA_MCP_TOKEN", t);
    }
    let mut child = c.spawn().unwrap();
    let stderr = child.stderr.take().unwrap();
    let srv = Server(child); // from here on any panic below kills and reaps the child
    let line = banner(stderr, "http://");
    let addr = host_port(&line);
    assert!(!line.contains(DUMMY_TOKEN), "banner must not print the token");
    (srv, addr)
}

/// POST JSON-RPC to /mcp. Returns (status, Mcp-Session-Id header, raw body).
fn post(addr: &str, session: Option<&str>, authorization: Option<&str>, body: Value) -> (u16, Option<String>, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    let body = body.to_string();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(id) = session {
        head += &format!("Mcp-Session-Id: {id}\r\n");
    }
    if let Some(a) = authorization {
        head += &format!("Authorization: {a}\r\n");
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
    let (status, _, _) = post(&addr, None, None, initialize());
    assert_eq!(status, 401);
    assert_eq!(post(&addr, None, Some("Bearer wrong"), initialize()).0, 401);
    assert_eq!(post(&addr, None, Some(&format!("Basic {DUMMY_TOKEN}")), initialize()).0, 401);
    assert_eq!(post(&addr, None, Some(&format!("Bearer {DUMMY_TOKEN}")), initialize()).0, 200);
    assert_eq!(post(&addr, None, Some(&format!("bearer {DUMMY_TOKEN}")), initialize()).0, 200, "the scheme name is case-insensitive");
    assert_eq!(post(&addr, None, Some(&format!("Bearer {}", DUMMY_TOKEN.to_uppercase())), initialize()).0, 401, "the token is case-sensitive");
}

#[test]
fn a_token_with_a_trailing_newline_still_authenticates() {
    let d = tempfile::tempdir().unwrap();
    let (_srv, addr) = start(d.path(), Some(&format!("{DUMMY_TOKEN}\n")));
    assert_eq!(post(&addr, None, Some(&format!("Bearer {DUMMY_TOKEN}")), initialize()).0, 200);
    assert_eq!(post(&addr, None, None, initialize()).0, 401);
}

#[test]
fn an_empty_token_never_authenticates() {
    let d = tempfile::tempdir().unwrap();
    // main treats an empty variable as no token, so the loopback server runs open rather than matching an empty credential.
    let (_srv, addr) = start(d.path(), Some(""));
    assert_eq!(post(&addr, None, None, initialize()).0, 200);
}

#[test]
fn another_loopback_address_serves_its_own_url() {
    let d = tempfile::tempdir().unwrap();
    let mut c = command(d.path(), "127.0.0.2:0");
    let mut child = c.spawn().unwrap();
    let stderr = child.stderr.take().unwrap();
    let srv = Server(child);
    let addr = host_port(&banner(stderr, "http://"));
    assert!(addr.starts_with("127.0.0.2:"), "{addr}");
    assert_eq!(post(&addr, None, None, initialize()).0, 200, "the printed URL must work (Host check)");
    drop(srv);
}

/// Runs a startup that must be refused: fails if it does not exit within 20 s (a regressed guard would keep serving).
fn refusal(c: &mut Command) -> String {
    let mut child = c.spawn().unwrap();
    let start = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > std::time::Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the server kept running; the guard did not refuse the bind");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let status = child.wait().unwrap();
    let mut msg = String::new();
    child.stderr.take().unwrap().read_to_string(&mut msg).unwrap();
    assert!(!status.success(), "{msg}");
    msg
}

#[test]
fn non_loopback_bind_needs_flag_and_a_long_token() {
    let d = tempfile::tempdir().unwrap();
    let guard = "needs --allow-remote";
    assert!(refusal(&mut command(d.path(), "0.0.0.0:0")).contains(guard), "no flag, no token");
    assert!(refusal(command(d.path(), "0.0.0.0:0").arg("--allow-remote")).contains(guard), "flag without token");
    assert!(refusal(command(d.path(), "0.0.0.0:0").env("RAGATTA_MCP_TOKEN", DUMMY_TOKEN)).contains(guard), "token without flag");
    assert!(refusal(command(d.path(), "0.0.0.0:0").arg("--allow-remote").env("RAGATTA_MCP_TOKEN", SHORT_TOKEN)).contains(guard), "token too short");
}

#[test]
fn a_remote_bind_with_flag_and_token_starts() {
    let d = tempfile::tempdir().unwrap();
    let mut c = command(d.path(), "0.0.0.0:0");
    c.arg("--allow-remote").env("RAGATTA_MCP_TOKEN", DUMMY_TOKEN);
    let mut child = c.spawn().unwrap();
    let stderr = child.stderr.take().unwrap();
    let srv = Server(child);
    let line = banner(stderr, "listening");
    assert!(!line.contains(DUMMY_TOKEN));
    drop(srv);
}
