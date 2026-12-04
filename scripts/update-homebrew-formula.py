#!/usr/bin/env python3
"""Deterministically render Formula/nativeview.rb from a release SHA256SUMS.txt file."""

from __future__ import annotations

import argparse
import os
import re
import sys
import tempfile
from pathlib import Path

SEMVER_RE = re.compile(
    r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$"
)
SHA256_LINE_RE = re.compile(r"^([0-9a-fA-F]{64})\s+\*?(.+)$")

DEFAULT_BASE_URL = "https://github.com/nativeview/nativeview/releases/download"

REQUIRED_TRIPLES: tuple[str, ...] = (
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
)


def parse_checksums(path: Path) -> dict[str, str]:
    """Parse SHA256SUMS.txt into a mapping of basename -> lowercase 64-hex sha256."""
    if not path.is_file():
        raise FileNotFoundError(f"checksums file not found: {path}")

    table: dict[str, str] = {}
    for line_no, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        stripped = raw.strip()
        if not stripped or stripped.startswith("#"):
            continue
        match = SHA256_LINE_RE.match(stripped)
        if not match:
            raise ValueError(f"{path}:{line_no}: malformed SHA-256 entry: {raw!r}")
        digest = match.group(1).lower()
        filename = Path(match.group(2).strip()).name
        table[filename] = digest
    return table


def resolve_archive(
    checksums: dict[str, str], version: str, triple: str
) -> tuple[str, str] | None:
    """Resolve expected CLI archive filename and SHA-256 (.tar.xz per §4.1, fallback .tar.gz)."""
    for ext in (".tar.xz", ".tar.gz"):
        filename = f"nv-v{version}-{triple}{ext}"
        if filename in checksums:
            return filename, checksums[filename]
    return None


def render_formula(version: str, checksums: dict[str, str], base_url: str) -> str:
    """Render deterministic Homebrew Formula/nativeview.rb for macOS & Linux arm64/x64."""
    resolved: dict[str, tuple[str, str]] = {}
    missing: list[str] = []

    for triple in REQUIRED_TRIPLES:
        entry = resolve_archive(checksums, version, triple)
        if entry is None:
            missing.append(f"nv-v{version}-{triple}.tar.{{xz,gz}}")
        else:
            resolved[triple] = entry

    if missing:
        raise ValueError(
            "missing required CLI archive checksum(s) in SHA256SUMS.txt: "
            + ", ".join(missing)
        )

    base = base_url.rstrip("/")
    mac_arm_file, mac_arm_sha = resolved["aarch64-apple-darwin"]
    mac_x64_file, mac_x64_sha = resolved["x86_64-apple-darwin"]
    lin_arm_file, lin_arm_sha = resolved["aarch64-unknown-linux-gnu"]
    lin_x64_file, lin_x64_sha = resolved["x86_64-unknown-linux-gnu"]

    return f"""# typed: false
# frozen_string_literal: true

class Nativeview < Formula
  desc "NativeView CLI — build, preview, and package native cross-platform UI apps from Rust"
  homepage "https://github.com/nativeview/nativeview"
  version "{version}"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "{base}/v{version}/{mac_arm_file}"
      sha256 "{mac_arm_sha}"
    end

    on_intel do
      url "{base}/v{version}/{mac_x64_file}"
      sha256 "{mac_x64_sha}"
    end
  end

  on_linux do
    on_arm do
      url "{base}/v{version}/{lin_arm_file}"
      sha256 "{lin_arm_sha}"
    end

    on_intel do
      url "{base}/v{version}/{lin_x64_file}"
      sha256 "{lin_x64_sha}"
    end
  end

  def install
    bin.install "nv"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/nv --version")
  end
end
"""


def write_idempotent(out_path: Path, content: str) -> bool:
    """Write content atomically only if changed. Returns True if file was updated."""
    if out_path.is_file() and out_path.read_text(encoding="utf-8") == content:
        return False

    out_path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=".nativeview.rb.", dir=str(out_path.parent))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(content)
        os.replace(tmp_path, out_path)
    except Exception:
        tmp_path.unlink(missing_ok=True)
        raise
    return True


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Render Formula/nativeview.rb deterministically from SHA256SUMS.txt."
    )
    parser.add_argument(
        "--version",
        required=True,
        help="Release version (strict semver, e.g. 0.1.0).",
    )
    parser.add_argument(
        "--checksums",
        required=True,
        type=Path,
        help="Path to SHA256SUMS.txt containing all 4 macOS/Linux CLI archives.",
    )
    parser.add_argument(
        "--out",
        required=True,
        type=Path,
        help="Output path for Formula/nativeview.rb.",
    )
    parser.add_argument(
        "--base-url",
        default=DEFAULT_BASE_URL,
        help=f"GitHub Releases download base URL (default: {DEFAULT_BASE_URL}).",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)

    if not SEMVER_RE.match(args.version):
        print(
            f"update-homebrew-formula.py: error: invalid semver --version '{args.version}'",
            file=sys.stderr,
        )
        return 1

    try:
        checksums = parse_checksums(args.checksums)
        rendered = render_formula(args.version, checksums, args.base_url)
        changed = write_idempotent(args.out, rendered)
    except Exception as exc:
        print(f"update-homebrew-formula.py: error: {exc}", file=sys.stderr)
        return 1

    state = "updated" if changed else "up-to-date"
    print(f"Homebrew formula {args.out} ({state}, v{args.version})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
