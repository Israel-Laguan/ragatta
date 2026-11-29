#!/usr/bin/env python3
"""usage: allcuts.py <binary> "<S004 tokens>" -> per cut/anchor/pass sha256 vs real baseline binary; prints differing ones with pixdiff."""
import hashlib, json, os, subprocess, sys, tempfile
ROOT = os.getcwd(); SCENE = "docs/schemas/scene-manifest.example.json"
BASE = f"{ROOT}/target/release/ragatta-cli"
cuts = [c["id"] for c in json.load(open(SCENE))["cuts"]]
def render(binary, env_tokens, cut, anchor, pas, out):
    env = dict(os.environ, WGPU_ADAPTER_NAME="llvmpipe", S004=env_tokens)
    subprocess.run([binary, "photo", "--software", "--scene", SCENE, "--cut", cut, "--anchor", anchor, "--pass", pas, "--out", out], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    return hashlib.sha256(open(out, "rb").read()).hexdigest()
d = tempfile.mkdtemp(prefix="s004-all-")
binary, tokens = sys.argv[1], sys.argv[2]
n = same = 0
for c in cuts:
    for a in ("start", "end"):
        for p in ("pbr", "mask"):
            h0 = render(BASE, "", c, a, p, f"{d}/b.png"); h1 = render(binary, tokens, c, a, p, f"{d}/t.png"); n += 1
            if h0 == h1: same += 1
            else:
                r = subprocess.run([sys.executable, "spikes/s004-bevy-tuned/pixdiff.py", f"{d}/b.png", f"{d}/t.png"], capture_output=True, text=True).stdout.strip()
                print(f"  {c} {a} {p}: {r}")
print(f"{same}/{n} renders byte-identical to baseline ({len(cuts)} cuts x start/end x pbr/mask) for tokens '{tokens}'")
