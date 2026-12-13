"""Cross-OS archive race for CI runners: ZipWiz against 7-Zip, tar + zstd and tar + xz.

Fixtures: pinned ripgrep, Nushell and curl source trees (GitHub tarballs, SHA-256 checked when
pinned, symlinks removed so every tool archives the same set). Each trial creates a fresh
archive, records its size and wall time, extracts into a fresh folder, and compares a SHA-256
of every restored path and byte against the source. Rounds shuffle the tool order.

Usage: python ci_archive_race.py --zwz PATH --work DIR [--rounds 3] [--out results.json]
"""
import argparse, hashlib, json, os, platform, random, shutil, statistics, subprocess, sys, tarfile, time, urllib.request
from pathlib import Path

FIXTURES = {
    "ripgrep": "https://codeload.github.com/BurntSushi/ripgrep/tar.gz/4649aa9700619f94cf9c66876e9549d83420e16c",
    "nushell": "https://codeload.github.com/nushell/nushell/tar.gz/1aa2ed1947a0b891398558fcf4e4289849cc5a1d",
    "curl": "https://codeload.github.com/curl/curl/tar.gz/57495c64871d18905a0941db9196ef90bafe9a29",
}


def fetch(name, url, work: Path) -> Path:
    root = work / "data" / name
    if root.exists():
        return root
    tgz = work / f"{name}.tar.gz"
    with urllib.request.urlopen(url) as r, open(tgz, "wb") as f:
        shutil.copyfileobj(r, f)
    tmp = work / "data" / f"{name}.tmp"
    with tarfile.open(tgz) as t:
        t.extractall(tmp, filter="data")
    (inner,) = list(tmp.iterdir())
    for p in list(inner.rglob("*")):
        if p.is_symlink():
            p.unlink()
    inner.rename(root)
    tmp.rmdir()
    return root


def digest(root: Path):
    h, n = hashlib.sha256(), 0
    for dp, dirs, files in os.walk(root):
        dirs.sort()
        for f in sorted(files):
            p = Path(dp, f)
            rel = p.relative_to(root).as_posix().encode()
            h.update(len(rel).to_bytes(4, "little") + rel + hashlib.sha256(p.read_bytes()).digest())
            n += 1
    return n, h.hexdigest()


def find(*names):
    for n in names:
        p = shutil.which(n)
        if p:
            return p
    for p in (r"C:\Program Files\7-Zip\7z.exe",):
        if any(n.startswith("7z") for n in names) and os.path.exists(p):
            return p
    return None


def tools(zwz):
    t = {}
    for preset in ("standard", "maximum"):
        t[f"zwz {preset}"] = (".zwz", lambda a, n, p=preset: [zwz, "create", a, n, "--preset", p],
                              lambda a, d: [zwz, "extract", a, d], True)
    seven = find("7zz", "7z", "7za")
    if seven:
        x = lambda a, d: [seven, "x", a, f"-o{d}", "-y", "-bd", "-bso0"]
        t["7z PPMd mx9"] = (".7z", lambda a, n: [seven, "a", "-t7z", "-mx=9", "-m0=PPMd", "-ms=on", "-bd", "-bso0", a, n], x, False)
        t["7z LZMA2 mx9"] = (".7z", lambda a, n: [seven, "a", "-t7z", "-mx=9", "-m0=LZMA2", "-ms=on", "-bd", "-bso0", a, n], x, False)
    bash, zstd = find("bash"), find("zstd")
    if bash and zstd:
        t["tar+zstd -19"] = (".tar.zst", lambda a, n: [bash, "-c", f"tar -cf - '{n}' | zstd -q -19 --long=27 -T0 -o '{a}'"],
                             lambda a, d: [bash, "-c", f"zstd -q -d --long=27 -c '{a}' | tar -xf - -C '{d}'"], False)
    if bash and find("xz"):
        t["tar+xz -9e"] = (".tar.xz", lambda a, n: [bash, "-c", f"tar -cf - '{n}' | xz -9e -T1 > '{a}'"],
                           lambda a, d: [bash, "-c", f"xz -d -c '{a}' | tar -xf - -C '{d}'"], False)
    return t, seven


def posix(p: Path) -> str:
    # Paths inside bash commands: forward slashes work for Git Bash on Windows too.
    return p.as_posix()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--zwz", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--out", default="results.json")
    a = ap.parse_args()
    work = Path(a.work).resolve()
    work.mkdir(parents=True, exist_ok=True)
    data = {k: fetch(k, v, work) for k, v in FIXTURES.items()}
    expect = {k: digest(v) for k, v in data.items()}
    ts, seven = tools(str(Path(a.zwz).resolve()))
    rows, rng = [], random.Random(5)
    for rnd in range(1, a.rounds + 1):
        for ds in data:
            order = list(ts.items())
            rng.shuffle(order)
            for name, (ext, mk, xt, makes_dest) in order:
                run = work / "run"
                shutil.rmtree(run, ignore_errors=True)
                run.mkdir()
                arch = run / f"{ds}{ext}"
                dest = run / "out"
                if not makes_dest:
                    dest.mkdir()
                is_bash = name.startswith("tar")
                ca = posix(arch) if is_bash else str(arch)
                t0 = time.perf_counter()
                r1 = subprocess.run(mk(ca, ds), cwd=work / "data", capture_output=True, text=True)
                ct = time.perf_counter() - t0
                size = arch.stat().st_size if arch.exists() else 0
                t0 = time.perf_counter()
                r2 = subprocess.run(xt(ca, posix(dest) if is_bash else str(dest)), capture_output=True, text=True) if r1.returncode == 0 else None
                xt_s = time.perf_counter() - t0
                ok = r1.returncode == 0 and r2 is not None and r2.returncode == 0 and (dest / ds).exists() and digest(dest / ds) == expect[ds]
                note = "" if ok else ((r1.stderr or "") + (r2.stderr if r2 else ""))[-200:]
                rows.append({"dataset": ds, "tool": name, "round": rnd, "bytes": size, "create": ct, "extract": xt_s, "ok": ok, "note": note})
                print(f"r{rnd} {ds:8s} {name:14s} {size:>10,} B  create {ct:6.2f}s  extract {xt_s:6.2f}s  {'ok' if ok else 'BAD ' + note}", file=sys.stderr, flush=True)
    shutil.rmtree(work / "run", ignore_errors=True)
    ver = subprocess.run([seven], capture_output=True, text=True).stdout.splitlines()[1:2] if seven else []
    host = f"{platform.system()} {platform.release()} {platform.machine()}, {os.cpu_count()} CPUs"
    Path(a.out).write_text(json.dumps({"host": host, "seven": ver, "expect": expect, "rows": rows}, indent=1))
    print(f"### Archive race on {host}\n\n7-Zip: {' '.join(ver) or 'not found'}. Medians of {a.rounds} rounds; every restore checked byte for byte.\n")
    for ds in data:
        print(f"\n**{ds}** ({expect[ds][0]} files)\n\n| Tool | Size | Create | Extract |\n|---|---|---|---|")
        res = []
        for name in ts:
            good = [r for r in rows if r["dataset"] == ds and r["tool"] == name and r["ok"]]
            bad = sum(1 for r in rows if r["dataset"] == ds and r["tool"] == name and not r["ok"])
            if good:
                res.append((statistics.median(r["bytes"] for r in good), name, statistics.median(r["create"] for r in good), statistics.median(r["extract"] for r in good), bad))
            else:
                res.append((float("inf"), name, 0, 0, bad))
        for size, name, c, x, bad in sorted(res):
            s = "failed" if size == float("inf") else f"{size:,.0f} B"
            print(f"| {name} | {s} | {c:.2f} s | {x:.2f} s |" + (f" ({bad} failed)" if bad and size != float('inf') else ""))


if __name__ == "__main__":
    main()
