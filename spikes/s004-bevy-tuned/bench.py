#!/usr/bin/env python3
"""S-004 benchmark, same method as spikes/s002-kiss3d/bench.py (os.wait4 wall + max RSS, llvmpipe, CUT-02).
usage: bench.py time|hash <label> <ragatta-cli binary> <pbr|mask> [runs] [outdir]
Run from the repo root. The PNG of the last run is kept at <outdir>/<label>_<pass>.png (default: $S004_OUT)."""
import hashlib, os, shutil, subprocess, sys, tempfile, time
ROOT = os.getcwd()
SCENE = "docs/schemas/scene-manifest.example.json"

def run(binary, pas, out):
    env = dict(os.environ, WGPU_ADAPTER_NAME="llvmpipe")
    cmd = [binary, "photo", "--software", "--scene", SCENE, "--cut", "CUT-02", "--pass", pas, "--out", out]
    t = time.perf_counter()
    p = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, status, ru = os.wait4(p.pid, 0)
    return time.perf_counter() - t, ru.ru_maxrss / 1024, os.waitstatus_to_exitcode(status)

def main():
    mode, label, binary, pas = sys.argv[1:5]
    n = int(sys.argv[5]) if len(sys.argv) > 5 else (10 if mode == "hash" else 6)
    keep = sys.argv[6] if len(sys.argv) > 6 else os.environ.get("S004_OUT")
    out = os.path.join(tempfile.mkdtemp(prefix="s004-"), "o.png")
    rows = []
    for i in range(n):
        if os.path.exists(out): os.remove(out)
        wall, rss, code = run(binary, pas, out)
        sha = hashlib.sha256(open(out, "rb").read()).hexdigest() if os.path.exists(out) else "-"
        rows.append((wall, rss, code, sha))
        print(f"{label} {pas} run{i+1}: {wall:.2f}s {rss:.0f}MB exit={code} {sha[:16]}")
    if keep and os.path.exists(out):
        os.makedirs(keep, exist_ok=True); shutil.copy(out, f"{keep}/{label}_{pas}.png")
    shutil.rmtree(os.path.dirname(out), ignore_errors=True)
    if mode == "hash":
        print(f"{label} {pas}: {len(set(r[3] for r in rows))} distinct hash(es) in {n} runs; nonzero exits: {sum(r[2] != 0 for r in rows)}; sha {rows[-1][3]}")
    else:
        w = rows[1:] or rows
        print(f"{label} {pas} warm (runs 2-{n}): wall {min(r[0] for r in w):.2f}-{max(r[0] for r in w):.2f}s, RSS {min(r[1] for r in w):.0f}-{max(r[1] for r in w):.0f}MB; sha {rows[-1][3][:16]}; nonzero exits {sum(r[2] != 0 for r in rows)}")
main()
