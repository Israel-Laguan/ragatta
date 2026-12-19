//! MCP over streamable HTTP: handshake + tools/list, token enforcement, remote-bind guard (HTTPS in `tls` builds).
//! Needs no GPU work and no gitignored models (test library only).

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const DUMMY_TOKEN: &str = "test-only-dummy-token";
#[cfg(feature = "tls")]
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
        .arg("--sessions-dir")
        .arg(d.join("sessions"))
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
    line.split("://").nth(1).and_then(|s| s.split("/mcp").next()).unwrap_or_else(|| panic!("no address in: {line}")).to_string()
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
    let list: Value = body.lines().filter_map(|s| s.strip_prefix("data:")).find_map(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| panic!("{body}"));
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for tool in
        ["capture_photo", "render_sequence", "get_scene_summary", "inspect_scene", "update_placements", "list_cuts", "inspect_cut", "clone_cut", "patch_cut"]
    {
        assert!(names.contains(&tool), "missing {tool}: {names:?}");
    }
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

/// T-040: the default build is local-only; no flag or token opens a remote bind.
#[cfg(not(feature = "tls"))]
#[test]
fn default_build_refuses_every_non_loopback_bind() {
    let d = tempfile::tempdir().unwrap();
    let guard = "needs a build with `--features tls`";
    assert!(refusal(&mut command(d.path(), "0.0.0.0:0")).contains(guard), "no token");
    assert!(refusal(command(d.path(), "0.0.0.0:0").env("RAGATTA_MCP_TOKEN", DUMMY_TOKEN)).contains(guard), "with a token");
}

/// Self-signed cert for 127.0.0.1/localhost in `d`, made with the openssl CLI so no private key is committed.
#[cfg(feature = "tls")]
fn test_cert(d: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let (cert, key) = (d.join("cert.pem"), d.join("key.pem"));
    let ok = Command::new("openssl")
        .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "1", "-subj", "/CN=ragatta-test"])
        .args(["-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1", "-keyout"])
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .stderr(Stdio::null())
        .status()
        .expect("openssl CLI");
    assert!(ok.success(), "openssl req failed");
    (cert, key)
}

#[cfg(feature = "tls")]
#[test]
fn non_loopback_bind_needs_flag_tls_and_a_long_token() {
    let d = tempfile::tempdir().unwrap();
    let (cert, key) = test_cert(d.path());
    let tls = |c: &mut Command| {
        c.arg("--tls-cert").arg(&cert).arg("--tls-key").arg(&key);
    };
    let guard = "needs --allow-remote";
    let mut c = command(d.path(), "0.0.0.0:0");
    tls(&mut c);
    assert!(refusal(&mut c).contains(guard), "tls, no flag, no token");
    let mut c = command(d.path(), "0.0.0.0:0");
    tls(c.arg("--allow-remote"));
    assert!(refusal(&mut c).contains(guard), "flag and tls without token");
    let mut c = command(d.path(), "0.0.0.0:0");
    tls(c.env("RAGATTA_MCP_TOKEN", DUMMY_TOKEN));
    assert!(refusal(&mut c).contains(guard), "token and tls without flag");
    let mut c = command(d.path(), "0.0.0.0:0");
    tls(c.arg("--allow-remote").env("RAGATTA_MCP_TOKEN", SHORT_TOKEN));
    assert!(refusal(&mut c).contains(guard), "token too short");
    assert!(
        refusal(command(d.path(), "0.0.0.0:0").arg("--allow-remote").env("RAGATTA_MCP_TOKEN", DUMMY_TOKEN)).contains(guard),
        "flag and token without tls (cleartext)"
    );
}

/// HTTPS status of an initialize POST via the curl CLI, trusting only `cert`; None when no HTTP response came back.
#[cfg(feature = "tls")]
fn https_status(url: &str, cert: &std::path::Path, token: Option<&str>) -> Option<u16> {
    let mut c = Command::new("curl");
    c.args(["-s", "-o", "/dev/null", "-w", "%{http_code}", "--max-time", "20", "--cacert"]).arg(cert);
    c.args(["-H", "Content-Type: application/json", "-H", "Accept: application/json, text/event-stream", "-d", &initialize().to_string()]);
    if let Some(t) = token {
        c.args(["-H", &format!("Authorization: Bearer {t}")]);
    }
    let out = c.arg(url).output().expect("curl CLI");
    String::from_utf8_lossy(&out.stdout).trim().parse().ok().filter(|s| *s != 0)
}

#[cfg(feature = "tls")]
#[test]
fn a_remote_bind_serves_https_and_enforces_the_token() {
    let d = tempfile::tempdir().unwrap();
    let (cert, key) = test_cert(d.path());
    let mut c = command(d.path(), "0.0.0.0:0");
    c.arg("--allow-remote").arg("--tls-cert").arg(&cert).arg("--tls-key").arg(&key).env("RAGATTA_MCP_TOKEN", DUMMY_TOKEN);
    let mut child = c.spawn().unwrap();
    let stderr = child.stderr.take().unwrap();
    let srv = Server(child);
    let line = banner(stderr, "listening");
    assert!(line.contains("https://") && !line.contains(DUMMY_TOKEN), "{line}");
    let port = host_port(&line).rsplit(':').next().unwrap().to_string();
    let url = format!("https://127.0.0.1:{port}/mcp");
    assert_eq!(https_status(&url, &cert, Some(DUMMY_TOKEN)), Some(200), "token over TLS");
    assert_eq!(https_status(&url, &cert, None), Some(401), "no token");
    assert_eq!(https_status(&format!("http://127.0.0.1:{port}/mcp"), &cert, Some(DUMMY_TOKEN)), None, "cleartext must get no HTTP response");
    drop(srv);
}

#[path = "common/authoring.rs"]
mod authoring;

#[test]
fn http_authoring() {
    let d = tempfile::tempdir().unwrap();
    let (_srv, addr) = start(d.path(), None);
    let (_, sid, _) = post(&addr, None, None, initialize());
    let sid = sid.unwrap();
    let request = |v| post(&addr, Some(&sid), None, v);
    assert_eq!(request(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).0, 202);
    authoring::mcp(|v| {
        let (status, _, body) = request(v);
        assert_eq!(status, 200);
        body.lines().filter_map(|s| s.strip_prefix("data:")).find_map(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| panic!("missing SSE result: {body}"))
    });
}
