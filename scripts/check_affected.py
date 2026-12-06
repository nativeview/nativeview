#!/usr/bin/env python3
"""Workspace packages a change affects, for `check-all.sh --quick` test selection.

Usage: check_affected.py <repo-root> <base-tree-ish> <tree-ish>

Prints `ALL` when every package must be tested: the diff is empty (the stage re-runs for another
reason, e.g. a toolchain change), or a changed file lies outside every workspace package (root
manifests, `Cargo.lock`, `.cargo/`, docs and fixtures that tests read by relative path).
Otherwise prints the packages owning a changed file plus everything that depends on them
(normal, dev and build edges, transitively), one name per line, sorted.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import PurePosixPath


def changed_files(root: str, base: str, tree: str) -> list[str]:
    out = subprocess.check_output(
        ["git", "-C", root, "-c", "core.quotePath=false", "diff-tree", "-r", "-z", "--no-renames",
         "--name-only", base, tree],
        text=True,
    )
    return [p for p in out.split("\0") if p]


def workspace_graph(root: str) -> tuple[dict[str, str], dict[str, set[str]]]:
    """(package dir relative to root -> name, name -> names of workspace packages it depends on)."""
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
            deps[by_id[node["id"]]["name"]] = {
                by_id[d]["name"] for d in node["dependencies"] if d in by_id}
    return dirs, deps


def owner(path: str, dirs: dict[str, str]) -> str | None:
    """The package whose directory most deeply contains `path`."""
    parts = PurePosixPath(path).parts
    for i in range(len(parts) - 1, 0, -1):
        name = dirs.get(str(PurePosixPath(*parts[:i])))
        if name:
            return name
    return dirs.get(".") if "." in dirs else None


def affected(files: list[str], dirs: dict[str, str], deps: dict[str, set[str]]) -> list[str] | None:
    if not files:
        return None
    owners = set()
    for path in files:
        name = owner(path, dirs)
        if name is None:
            return None
        owners.add(name)
    rdeps: dict[str, set[str]] = {name: set() for name in deps}
    for name, ds in deps.items():
        for d in ds:
            rdeps[d].add(name)
    seen, stack = set(owners), list(owners)
    while stack:
        for r in rdeps[stack.pop()]:
            if r not in seen:
                seen.add(r)
                stack.append(r)
    return sorted(seen)


def main() -> int:
    root, base, tree = sys.argv[1:4]
    dirs, deps = workspace_graph(root)
    result = affected(changed_files(root, base, tree), dirs, deps)
    print("ALL" if result is None else "\n".join(result))
    return 0


if __name__ == "__main__":
    sys.exit(main())
