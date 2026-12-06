#!/usr/bin/env python3
"""Seed a fresh worktree's cargo target dir from a saved one (docs/iteration-speed.md, "Cold worktree builds").

`save`    clones `<target>/debug/{.fingerprint,build,deps}` of a finished build of a clean worktree
          into the seed dir and records, per tracked file, its git blob and mtime.
`restore` clones the seed into this worktree's target dir (APFS `cp -c`, no `incremental/`),
          points the recorded build-script outputs at the new target dir, and gives every tracked
          file whose git blob equals the seed's the seed's mtime.
`sync`    the mtime step alone, for gitignored `*.generated.*` files: run it after
          `cargo xtask codegen abi` has regenerated them in the new worktree.

Why this is exact: cargo decides freshness by comparing source mtimes with the fingerprint's. A
checkout stamps every file "now", so every workspace crate looks dirty. Restoring the *real* mtime
of a file whose bytes are identical changes nothing cargo could observe; a file that differs (or
was edited after the seed's build, which gave it a newer mtime) keeps a newer mtime and rebuilds,
with everything downstream of it. Fingerprints also hash the rustc version, flags, features and
profile, so a different toolchain or configuration rebuilds instead of reusing anything.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

PROFILE = "debug"
PARTS = (".fingerprint", "build", "deps")
GENERATED = re.compile(r"(\.generated[./]|(^|/)generated/)")
BUILD_TEXT_OUTPUTS = ("output", "root-output", "stderr")
SEED_ROOT = Path(os.environ.get("NV_TARGET_SEED_DIR") or Path.home() / ".cache/native-view-engine/target-seed")


def git(repo: Path, *args: str) -> bytes:
    return subprocess.run(["git", "-C", str(repo), *args], check=True, stdout=subprocess.PIPE).stdout


def tracked_blobs(repo: Path) -> dict[str, str]:
    """Tracked path -> blob id from the index (`<mode> <blob> <stage>\\t<path>`, NUL separated)."""
    out = {}
    for rec in git(repo, "ls-files", "-s", "-z").split(b"\0"):
        if rec:
            meta, path = rec.split(b"\t", 1)
            out[path.decode()] = meta.split()[1].decode()
    return out


def generated_blobs(repo: Path) -> dict[str, str]:
    """Gitignored generated files (`*.generated.*`, `generated/` dirs) -> blob id of their bytes.
    `--directory` keeps `target/` and `node_modules/` out of the listing; a collapsed `generated/` dir is walked."""
    listed = [p.decode() for p in git(repo, "ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z").split(b"\0") if p]
    paths = []
    for entry in filter(GENERATED.search, listed):
        if entry.endswith("/"):
            paths += [str(f.relative_to(repo)) for f in sorted((repo / entry).rglob("*")) if f.is_file()]
        else:
            paths.append(entry)
    if not paths:
        return {}
    ids = subprocess.run(["git", "-C", str(repo), "hash-object", "--stdin-paths"], check=True, input="\n".join(paths) + "\n",
                         text=True, stdout=subprocess.PIPE).stdout.split()
    return dict(zip(paths, ids))


def snapshot(repo: Path) -> dict[str, str]:
    return {**tracked_blobs(repo), **generated_blobs(repo)}


def dir_signatures(files: dict[str, str]) -> dict[str, str]:
    """Directory -> digest of every (path, blob) beneath it. Cargo's `rerun-if-changed=<dir>` looks at the
    newest mtime inside the directory, so a directory gets the seed's mtime only when its whole subtree matches."""
    beneath: dict[str, list[str]] = {}
    for path, blob in files.items():
        parent = Path(path).parent
        while str(parent) != ".":
            beneath.setdefault(str(parent), []).append(f"{path}\0{blob}")
            parent = parent.parent
    return {d: hashlib.sha1("\n".join(sorted(items)).encode()).hexdigest() for d, items in beneath.items()}


def modified(repo: Path) -> set[str]:
    return {p.decode() for p in git(repo, "ls-files", "-m", "-d", "-z").split(b"\0") if p}


def clone(src: Path, dst: Path) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["cp", "-c", "-R", "-p", str(src), str(dst)], check=True)


def target_dir(repo: Path) -> Path:
    return Path(os.environ.get("CARGO_TARGET_DIR") or repo / "target").resolve()


def top_level_files(profile_dir: Path) -> list[Path]:
    return [f for f in profile_dir.iterdir() if f.is_file() and f.name != ".cargo-lock"]


def save(repo: Path, target: Path) -> int:
    if git(repo, "status", "--porcelain", "--untracked-files=no").strip():
        print("worktree-seed: refusing to save from a dirty worktree", file=sys.stderr)
        return 1
    src = target / PROFILE
    if not (src / ".fingerprint").is_dir():
        print(f"worktree-seed: no build in {src}", file=sys.stderr)
        return 1
    blobs = snapshot(repo)
    files = {}
    for path, blob in blobs.items():
        try:
            files[path] = [blob, os.lstat(repo / path).st_mtime_ns]
        except OSError:
            pass
    dirs = {d: [sig, os.lstat(repo / d).st_mtime_ns] for d, sig in dir_signatures(blobs).items()}
    tracked = tracked_blobs(repo)
    tracked_dirs = {d: [sig, dirs[d][1]] for d, sig in dir_signatures(tracked).items()}
    tmp = SEED_ROOT.with_name(f"{SEED_ROOT.name}.tmp{os.getpid()}")
    shutil.rmtree(tmp, ignore_errors=True)
    for part in PARTS:
        clone(src / part, tmp / PROFILE / part)
    for top in top_level_files(src):  # uplifted binaries/dylibs: cargo expects them next to `deps/`
        clone(top, tmp / PROFILE / top.name)
    (tmp / "manifest.json").write_text(json.dumps({"target": str(target), "files": files, "dirs": dirs, "tracked_dirs": tracked_dirs}))
    old = SEED_ROOT.with_name(f"{SEED_ROOT.name}.old{os.getpid()}")
    if SEED_ROOT.exists():
        SEED_ROOT.rename(old)
    tmp.rename(SEED_ROOT)
    shutil.rmtree(old, ignore_errors=True)
    print(f"worktree-seed: saved {len(files)} files + {PROFILE} artifacts of {target} to {SEED_ROOT}")
    return 0


def retarget_build_outputs(build: Path, old: bytes, new: bytes) -> int:
    n = 0
    for run in build.iterdir():
        for name in BUILD_TEXT_OUTPUTS:
            f = run / name
            if f.is_file():
                data = f.read_bytes()
                if old in data:
                    st = f.stat()
                    f.write_bytes(data.replace(old, new))
                    os.utime(f, ns=(st.st_atime_ns, st.st_mtime_ns))  # a newer output would dirty every dependent
                    n += 1
    return n


def sync_mtimes(repo: Path, manifest: dict, generated: bool) -> int:
    """`generated=False` (before codegen: those files do not exist yet) matches directories on tracked files only."""
    dirty = modified(repo)
    blobs = snapshot(repo) if generated else tracked_blobs(repo)
    synced = 0
    for path, blob in blobs.items():
        seeded = manifest["files"].get(path)
        if seeded is None or seeded[0] != blob or path in dirty:
            continue
        try:
            os.utime(repo / path, ns=(seeded[1], seeded[1]), follow_symlinks=False)
            synced += 1
        except OSError:
            pass
    seeded_dirs = manifest["dirs" if generated else "tracked_dirs"]
    for d, sig in dir_signatures({p: b for p, b in blobs.items() if p not in dirty}).items():
        seeded = seeded_dirs.get(d)
        if seeded is not None and seeded[0] == sig:
            os.utime(repo / d, ns=(seeded[1], seeded[1]))
    return synced


def restore(repo: Path, target: Path, force: bool) -> int:
    manifest_path = SEED_ROOT / "manifest.json"
    if not manifest_path.is_file():
        print(f"worktree-seed: no seed at {SEED_ROOT} (run `scripts/worktree-setup.sh save` after a gate); building cold")
        return 0
    dst = target / PROFILE
    if (dst / ".fingerprint").exists() and not force:
        print(f"worktree-seed: {dst} already has a build; leaving it (--force to replace)")
        return 0
    manifest = json.loads(manifest_path.read_text())
    for part in PARTS:
        shutil.rmtree(dst / part, ignore_errors=True)
        clone(SEED_ROOT / PROFILE / part, dst / part)
    for top in top_level_files(SEED_ROOT / PROFILE):
        clone(top, dst / top.name)
    patched = retarget_build_outputs(dst / "build", manifest["target"].encode(), str(target).encode())
    synced = sync_mtimes(repo, manifest, generated=False)
    print(f"worktree-seed: seeded {dst} ({patched} build outputs retargeted); {synced} tracked files share the seed's bytes and mtime")
    return 0


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mode", choices=("save", "restore", "sync"))
    p.add_argument("--force", action="store_true")
    args = p.parse_args()
    repo = Path(git(Path.cwd(), "rev-parse", "--show-toplevel").decode().strip())
    target = target_dir(repo)
    if args.mode == "save":
        return save(repo, target)
    if args.mode == "sync":
        if not (SEED_ROOT / "manifest.json").is_file():
            return 0
        manifest = json.loads((SEED_ROOT / "manifest.json").read_text())
        print(f"worktree-seed: {sync_mtimes(repo, manifest, generated=True)} files share the seed's bytes and mtime")
        return 0
    return restore(repo, target, args.force)


if __name__ == "__main__":
    sys.exit(main())
