#!/usr/bin/env python3
"""S-002 benchmark: process wall time + max RSS via os.wait4 (same method as T-025), and SHA-256 determinism.
usage: bench.py time <kiss3d|bevy> <pbr|mask> [runs]   |   bench.py hash <kiss3d|bevy> <pbr|mask> [runs]
Run from the repo root. Extra env (e.g. LP_NUM_THREADS) is inherited."""
import hashlib, os, subprocess, sys, tempfile, time

ROOT = os.getcwd()
SCENE = "docs/schemas/scene-manifest.example.json"
BIN = {"kiss3d": [f"{ROOT}/spikes/s002-kiss3d/target/release/s002-kiss3d"],
       "bevy": [f"{ROOT}/target/release/ragatta-cli", "photo", "--software"]}

def run(which, pas, out):
    env = dict(os.environ, WGPU_ADAPTER_NAME="llvmpipe")
    cmd = BIN[which] + ["--scene", SCENE, "--cut", "CUT-02", "--pass", pas, "--out", out]
    t = time.perf_counter()
    p = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, status, ru = os.wait4(p.pid, 0)
    return time.perf_counter() - t, ru.ru_maxrss / 1024, os.waitstatus_to_exitcode(status)

def main():
    mode, which, pas = sys.argv[1:4]
    n = int(sys.argv[4]) if len(sys.argv) > 4 else (10 if mode == "hash" else 6)
    out = os.path.join(tempfile.mkdtemp(prefix="s002-"), "o.png")
    rows = []
    for i in range(n):
        if os.path.exists(out): os.remove(out)
        wall, rss, code = run(which, pas, out)
        sha = hashlib.sha256(open(out, "rb").read()).hexdigest() if os.path.exists(out) else "-"
        rows.append((wall, rss, code, sha))
        print(f"{which} {pas} run{i+1}: {wall:.2f}s {rss:.0f}MB exit={code} {sha[:16]}")
    if mode == "hash":
        print(f"{which} {pas}: {len(set(r[3] for r in rows))} distinct hash(es) in {n} runs; nonzero exits: {sum(r[2] != 0 for r in rows)}")
    else:
        w = rows[1:] or rows  # run 1 may pay a cold disk cache
        print(f"{which} {pas} warm (runs 2-{n}): wall {min(r[0] for r in w):.2f}-{max(r[0] for r in w):.2f}s, RSS {min(r[1] for r in w):.0f}-{max(r[1] for r in w):.0f}MB")

main()
