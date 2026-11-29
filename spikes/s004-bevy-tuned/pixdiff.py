#!/usr/bin/env python3
"""usage: pixdiff.py baseline.png tuned.png -> hash equality, differing pixels, max channel diff"""
import hashlib, sys, numpy as np
from PIL import Image
a, b = sys.argv[1:3]
if hashlib.sha256(open(a,'rb').read()).digest() == hashlib.sha256(open(b,'rb').read()).digest():
    print("IDENTICAL (same SHA-256)"); sys.exit(0)
x = np.asarray(Image.open(a).convert("RGB"), dtype=int); y = np.asarray(Image.open(b).convert("RGB"), dtype=int)
if x.shape != y.shape: print("SIZE DIFFERS", x.shape, y.shape); sys.exit(1)
d = np.abs(x - y).max(axis=2)
print(f"DIFFERS: {(d>0).sum()} / {d.size} px differ ({100*(d>0).mean():.3f}%), max channel diff {d.max()}, px with diff>8: {(d>8).sum()}")
