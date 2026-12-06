#!/usr/bin/env python3
"""Workspace packages a change affects, for `check-all.sh --quick` test selection.

Usage: check_affected.py <repo-root> <base-tree-ish> <tree-ish>
       check_affected.py <repo-root> --files <path>...   (the paths a change touched; scripts/test-affected.sh)

Prints `ALL` when every package must be tested:
- the diff is empty (the stage re-runs for another reason, e.g. a toolchain change);
- a manifest or lock file changed (`Cargo.toml` / `Cargo.lock` anywhere: workspace feature
  unification can change any package's build);
- a changed file lies outside every workspace package and no package declares reading it.

Otherwise prints one `<package>\t<has-doctests 0|1>` line per affected package, sorted:
- packages owning a changed file, plus everything that depends on them (normal, dev and build
  edges, transitively);
- packages whose Rust sources read a changed file outside their own directory: a relative
  literal (`include_str!("../../x")`, `"../fixtures"`, `rerun-if-changed=../x`) resolved against
  the source file (`include_*!`) or the manifest dir (runtime reads, build scripts), plus their
  dependents, since `include_*!` / build-script inputs change the compiled crate;
- packages that read paths they compute at runtime (`.join("..")`, `workspace_root`,
  `repo_root`, `CARGO_MANIFEST_DIR` walked up with `.parent()` / `.ancestors()`): any change
  selects them (not their dependents: the reads are in their own tests).
"""

from __future__ import annotations

import json
import os
import posixpath
import re
import subprocess
import sys
from pathlib import PurePosixPath

MANIFESTS = ("Cargo.toml", "Cargo.lock")
# `"../x"`, `"/../x"` (the tail of `concat!(env!("CARGO_MANIFEST_DIR"), "/../x")`) or
# `"cargo:rerun-if-changed=../x"` (build scripts; relative to the manifest dir), optionally the
# argument of `include_str!` / `include_bytes!` (relative to the source file).
RELATIVE_LITERAL = re.compile(
    r'(include_(?:str|bytes)!\s*\(\s*)?"(?:cargo::?rerun-if-changed=)?(?:/)?((?:\.\./)+[^"]*)"')
COMPUTED_PATH = re.compile(r'\.join\(\s*"\.\."\s*\)|"\.\."|workspace_root|repo_root|REPO_ROOT')
# A literal path ends at the first character a path never holds in these sources (escapes,
# format holes, anchors, globs).
PATH_END = re.compile(r'[\\{}#?*\s]')


def git(root: str, *args: str) -> str:
    return subprocess.check_output(["git", "-C", root, "-c", "core.quotePath=false", *args], text=True)


def changed_files(root: str, base: str, tree: str) -> list[str]:
    """Paths that differ between two tree-ishes. The gate's snapshot trees live in the object
    directory `NV_SNAPSHOT_OBJECTS` (the repository's objects as alternates)."""
    env = dict(os.environ)
    snapshots = env.get("NV_SNAPSHOT_OBJECTS")
    if snapshots:
        common = git(root, "rev-parse", "--path-format=absolute", "--git-common-dir").strip()
        env.update(GIT_OBJECT_DIRECTORY=snapshots, GIT_ALTERNATE_OBJECT_DIRECTORIES=f"{common}/objects")
    out = subprocess.check_output(
        ["git", "-C", root, "-c", "core.quotePath=false", "diff-tree", "-r", "-z", "--no-renames",
         "--name-only", base, tree], text=True, env=env)
    return [p for p in out.split("\0") if p]


class Workspace:
    def __init__(self, dirs: dict[str, str], deps: dict[str, set[str]], doctests: dict[str, bool]):
        self.dirs = dirs  # package dir (repo-relative, "." for the root) -> name
        self.deps = deps  # name -> workspace packages it depends on
        self.doctests = doctests  # name -> has a lib target with doctests
        self.reads: dict[str, set[str]] = {}  # name -> repo-relative paths it reads outside its dir
        self.reads_anything: set[str] = set()


def load_workspace(root: str) -> Workspace:
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked"], cwd=root, text=True))
    ws_root = PurePosixPath(meta["workspace_root"])
    members = set(meta["workspace_members"])
    by_id = {p["id"]: p for p in meta["packages"] if p["id"] in members}
    dirs = {str(PurePosixPath(p["manifest_path"]).parent.relative_to(ws_root)): p["name"]
            for p in by_id.values()}
    deps: dict[str, set[str]] = {p["name"]: set() for p in by_id.values()}
    for node in meta["resolve"]["nodes"]:
        if node["id"] in by_id:
            deps[by_id[node["id"]]["name"]] = {by_id[d]["name"] for d in node["dependencies"] if d in by_id}
    doctests = {p["name"]: any(t.get("doctest") and {"lib", "rlib", "proc-macro"} & set(t["kind"])
                               for t in p["targets"]) for p in by_id.values()}
    ws = Workspace(dirs, deps, doctests)
    scan_reads(ws, root, git(root, "ls-files", "-z", "*.rs").split("\0"))
    return ws


def owner(path: str, dirs: dict[str, str]) -> str | None:
    """The package whose directory most deeply contains `path`."""
    parts = PurePosixPath(path).parts
    for i in range(len(parts) - 1, 0, -1):
        name = dirs.get(str(PurePosixPath(*parts[:i])))
        if name:
            return name
    return dirs.get(".")


def scan_reads(ws: Workspace, root: str, rs_files: list[str]) -> None:
    pkg_dir = {name: d for d, name in ws.dirs.items()}
    for path in rs_files:
        name = owner(path, ws.dirs) if path else None
        if name is None:
            continue
        try:
            with open(posixpath.join(root, path), encoding="utf-8", errors="ignore") as f:
                text = f.read()
        except OSError:
            continue
        add_reads(ws, name, pkg_dir[name], path, text)


def add_reads(ws: Workspace, name: str, pkg: str, path: str, text: str) -> None:
    for m in RELATIVE_LITERAL.finditer(text):
        base = posixpath.dirname(path) if m.group(1) else pkg
        literal = PATH_END.split(m.group(2), 1)[0]
        target = posixpath.normpath(posixpath.join(base, literal))
        if target in (".", "") or target.startswith("../"):
            ws.reads_anything.add(name)  # the repo root or above it
        elif pkg != "." and not (target + "/").startswith(pkg + "/"):
            ws.reads.setdefault(name, set()).add(target)
    if COMPUTED_PATH.search(text) or (
            "CARGO_MANIFEST_DIR" in text and (".parent()" in text or ".ancestors()" in text)):
        ws.reads_anything.add(name)


def under(path: str, prefix: str) -> bool:
    return path == prefix or path.startswith(prefix.rstrip("/") + "/")


def affected(files: list[str], ws: Workspace) -> list[str] | None:
    if not files or any(PurePosixPath(p).name in MANIFESTS for p in files):
        return None
    roots: set[str] = set()
    for path in files:
        readers = {n for n, targets in ws.reads.items() if any(under(path, t) for t in targets)}
        name = owner(path, ws.dirs)
        if name is None and not readers:
            return None
        roots |= readers | ({name} if name else set())
    rdeps: dict[str, set[str]] = {name: set() for name in ws.deps}
    for name, ds in ws.deps.items():
        for d in ds:
            rdeps[d].add(name)
    seen, stack = set(roots), list(roots)
    while stack:
        for r in rdeps[stack.pop()]:
            if r not in seen:
                seen.add(r)
                stack.append(r)
    return sorted(seen | ws.reads_anything)


def main() -> int:
    root = sys.argv[1]
    files = sys.argv[3:] if sys.argv[2] == "--files" else changed_files(root, *sys.argv[2:4])
    ws = load_workspace(root)
    result = affected(files, ws)
    if result is None:
        print("ALL")
    else:
        for name in result:
            print(f"{name}\t{int(ws.doctests.get(name, False))}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
