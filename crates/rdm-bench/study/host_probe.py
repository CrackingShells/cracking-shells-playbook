#!/usr/bin/env python3
"""Rates that budget.py assumes for dlb2 and bic-msi: copy, unpack, stat walk and hash per file.
Run by the coordinator, NOT by the agent:  python3 -I host_probe.py <empty scratch dir> [files=10000]
Prints one line of us per file for each step; paste it back and set COPY_US / UNPACK_US / HASH_US per host in budget.py.
Uses the 480-byte JSON-like files of a real master, files spread over 3 directories like nodes/_amendments/_comments."""
import hashlib, os, shutil, subprocess, sys, tarfile, time
root, n = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 10000
assert not os.path.exists(root) or not os.listdir(root), "give an empty directory"
src = os.path.join(root, "src"); body = (b'{"k":"' + b"x" * 460 + b'"}')
for d in ("nodes", "_amendments", "_comments"): os.makedirs(os.path.join(src, d))
t0 = time.perf_counter(); ds = ("nodes", "_amendments", "_comments")
for i in range(n):
    p = os.path.join(src, ds[i % 3], f"{i:08d}.json")
    with open(p, "wb") as f: f.write(body)
    os.utime(p, ns=(1_700_000_000_000_000_000 + i, 1_700_000_000_000_000_000 + i))
def us(t): return round((time.perf_counter() - t) / n * 1e6, 1)
print("create+utime us/file", us(t0))
t = time.perf_counter(); shutil.copytree(src, os.path.join(root, "copy"), copy_function=shutil.copy2); print("copy (read,create,write,utime) us/file", us(t))
tar = os.path.join(root, "a.tar.gz")
with tarfile.open(tar, "w:gz", format=tarfile.PAX_FORMAT) as tf: tf.add(src, arcname="m")
t = time.perf_counter(); os.makedirs(os.path.join(root, "x")); subprocess.run(["tar", "-xzf", tar, "-C", os.path.join(root, "x")], check=True); print("unpack (system tar) us/file", us(t))
t = time.perf_counter(); c = 0
for d, _, fs in os.walk(os.path.join(root, "x")):
    for f in fs: os.stat(os.path.join(d, f)); c += 1
print("stat walk us/file", us(t), "files", c)
t = time.perf_counter()
for d, _, fs in os.walk(os.path.join(root, "x")):
    for f in fs: hashlib.sha256(open(os.path.join(d, f), "rb").read()).digest()
print("read+hash us/file", us(t))
a = os.stat(os.path.join(src, "nodes", "00000000.json")).st_mtime_ns; b = os.stat(os.path.join(root, "x", "m", "nodes", "00000000.json")).st_mtime_ns
print("mtime ns kept through tar:", a == b, a, b)
shutil.rmtree(root + "/src"); shutil.rmtree(root + "/copy"); shutil.rmtree(root + "/x"); os.remove(tar)
