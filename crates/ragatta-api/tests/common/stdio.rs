//! Script the real stdio server. Bound reads so a wedged child cannot hang a test.
use super::{Server, spawn};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub struct Client {
    server: Server,
    replies: mpsc::Receiver<Value>,
    id: u64,
}

impl Client {
    pub fn new(out: &Path, sessions: &Path) -> Self {
        let mut server = spawn(out, &["--mcp-stdio", "--library", "assets/test/test-library.json", "--sessions-dir", sessions.to_str().unwrap()]);
        let stdout = server.0.stdout.take().unwrap();
        let stderr = server.0.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                eprintln!("{line}");
            }
        });
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(serde_json::from_str(&line).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut client = Self { server, replies, id: 1 };
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}});
        assert!(client.rpc(init)["result"]["serverInfo"].is_object());
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        client
    }

    fn send(&mut self, msg: Value) {
        writeln!(self.server.0.stdin.as_mut().unwrap(), "{msg}").unwrap();
    }

    pub fn rpc(&mut self, req: Value) -> Value {
        self.request(req, Instant::now() + Duration::from_secs(60))
    }

    fn request(&mut self, req: Value, deadline: Instant) -> Value {
        let id = req["id"].clone();
        self.send(req);
        loop {
            let v = self.replies.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap_or_else(|e| panic!("MCP reply {id}: {e}"));
            if v["id"] == id {
                return v;
            }
        }
    }

    pub fn call(&mut self, name: &str, args: Value) -> Value {
        self.call_until(name, args, Instant::now() + Duration::from_secs(60))
    }

    pub fn call_until(&mut self, name: &str, args: Value, deadline: Instant) -> Value {
        self.id += 1;
        let req = json!({"jsonrpc":"2.0","id":self.id,"method":"tools/call","params":{"name":name,"arguments":args}});
        let reply = self.request(req, deadline);
        assert_eq!(reply["result"]["isError"], false, "{name}: {reply}");
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}
