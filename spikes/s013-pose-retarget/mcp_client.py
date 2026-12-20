#!/usr/bin/env python3
"""Minimal stdlib MCP client for `ragatta-api --mcp-stdio` (T-068).

Speaks the MCP stdio transport directly: newline-delimited JSON-RPC 2.0, `initialize` then `notifications/initialized`,
then `tools/call`. Mirrors crates/ragatta-api/tests/common/stdio.rs. Every store (sessions, renders, blobs) lives under
`run_dir`, so a calibration run never touches the default `.ragatta/` or `renders/`.
"""

import json
import os
import queue
import subprocess
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class McpError(RuntimeError):
    pass


def find_server():
    """`RAGATTA_API`, else the most recently built binary in target/ (a stale release build must not win), else None."""
    if os.environ.get("RAGATTA_API"):
        return Path(os.environ["RAGATTA_API"])
    built = [exe for exe in (ROOT / "target" / p / "ragatta-api" for p in ("release", "debug")) if exe.exists()]
    return max(built, key=lambda exe: exe.stat().st_mtime, default=None)


class McpClient:
    def __init__(self, library, run_dir, server=None, software=False, timeout=300.0):
        server = server or find_server()
        if server is None:
            raise McpError("no ragatta-api binary: build it (cargo build -p ragatta-api) or set RAGATTA_API")
        run_dir = Path(run_dir)
        for sub in ("sessions", "out", "blobs"):
            (run_dir / sub).mkdir(parents=True, exist_ok=True)
        cmd = [str(server), "--mcp-stdio", "--library", str(library), "--sessions-dir", str(run_dir / "sessions"),
               "--out-dir", str(run_dir / "out"), "--blob-dir", str(run_dir / "blobs")]
        if software:
            cmd.append("--software")
        self.out_dir = run_dir / "out"
        self.timeout = timeout
        self.log = open(run_dir / "server.log", "a")
        self.proc = subprocess.Popen(cmd, cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.log, text=True, bufsize=1)
        self.replies = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()
        self.next_id = 0
        init = self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "s013-calibration", "version": "1"}})
        if "serverInfo" not in init:
            raise McpError(f"initialize: {init}")
        self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def _read(self):
        for line in self.proc.stdout:
            if line.strip():
                self.replies.put(json.loads(line))
        self.replies.put(None)  # EOF

    def _send(self, msg):
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()

    def request(self, method, params):
        self.next_id += 1
        rid = self.next_id
        self._send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        while True:
            try:
                msg = self.replies.get(timeout=self.timeout)
            except queue.Empty:
                raise McpError(f"{method}: no reply within {self.timeout}s") from None
            if msg is None:
                raise McpError(f"{method}: server exited (see server.log)")
            if msg.get("id") == rid:
                if "error" in msg:
                    raise McpError(f"{method}: {msg['error']}")
                return msg["result"]

    def call(self, name, args=None):
        """Calls a tool and returns its JSON payload (content[0]); a tool error raises McpError."""
        result = self.request("tools/call", {"name": name, "arguments": args or {}})
        text = result["content"][0]["text"]
        if result.get("isError"):
            raise McpError(f"{name}: {text}")
        return json.loads(text)

    def close(self):
        if self.proc.poll() is None:
            self.proc.stdin.close()
            try:
                self.proc.wait(timeout=30)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        self.proc.stdout.close()
        self.log.close()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


# The default pair ships with the repository. These optional local characters keep their
# library attribution and axis conventions. Complete the maps only in the run directory.
LOCAL_RIGS = {
    "ROCKETBOX": ("spikes/s013-pose-retarget/rocketbox.json", {}),
    "CHAR-SKETCHFAB-B": ("assets/library.json", {
        "spine": "mixamorig_Spine_02", "chest": "mixamorig_Spine2_04", "neck": "mixamorig_Neck_05",
        "head": "mixamorig_Head_06", "eye.L": "mixamorig_LeftEye_09", "eye.R": "mixamorig_RightEye_08",
        "hand.L": "mixamorig_LeftHand_013", "hand.R": "mixamorig_RightHand_037",
        "foot.L": "mixamorig_LeftFoot_064", "foot.R": "mixamorig_RightFoot_059",
    }),
    "SUIT": ("spikes/s011-matrix-stress/library.json", {
        "hand.L": "Hand_L_029", "hand.R": "Hand_R_048", "foot.L": "Foot_L_065", "foot.R": "Foot_R_069",
        "eye.L": "Eye_L_015", "eye.R": "Eye_R_016",
    }),
}


def calibration_library(out_path, rigs=None):
    """Write an isolated library for the selected rigs, leaving the source profiles intact."""
    maps = {"TEST-RIGGEDFIGURE": "figure.map.json", "TEST-CESIUMMAN": "cesium.map.json"}
    out = []
    for rig in dict.fromkeys(rigs or maps):
        if rig in maps:
            path = ROOT / "assets/test/legacy-library.json"
            extra = json.loads((ROOT / "docs/spikes" / maps[rig]).read_text())["boneMap"]
        else:
            library, extra = LOCAL_RIGS[rig]
            path = ROOT / library
        if not path.is_file():
            raise FileNotFoundError(f"{rig} needs the local library at {path}")
        doc=json.loads(path.read_text())
        asset = next((a for a in (doc["assets"] if isinstance(doc,dict) else doc) if a["id"] == rig), None)
        if not asset:
            raise ValueError(f"{rig} is missing from {path}")
        source = (path.parent / asset["sourceUri"]).resolve()
        if not source.is_file():
            raise FileNotFoundError(f"{rig} needs the local model at {source}")
        asset["boneMap"] = {**asset.get("boneMap", {}), **extra}
        asset["sourceUri"] = str(source)
        out.append(asset)
    out_path = Path(out_path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(out, indent=2))
    return out_path
