#!/usr/bin/env python3
"""Deterministic generator for the 48-icon Multicolor Signature Animated Icon Pack."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from pack_controls_a import CONTROLS_ICONS_A
from pack_controls_b import CONTROLS_ICONS_B
from pack_media_a import MEDIA_ICONS_A
from pack_media_b import MEDIA_ICONS_B
from pack_nav_a import NAV_ICONS_A
from pack_nav_b import NAV_ICONS_B
from pack_social_a import SOCIAL_ICONS_A
from pack_social_b import SOCIAL_ICONS_B
from pack_social_c import SOCIAL_ICONS_C


def main() -> None:
    tools_dir = Path(__file__).resolve().parent
    out_dir = tools_dir.parent / "signature"
    out_dir.mkdir(parents=True, exist_ok=True)

    all_icons = [
        *SOCIAL_ICONS_A, *SOCIAL_ICONS_B, *SOCIAL_ICONS_C,
        *NAV_ICONS_A, *NAV_ICONS_B,
        *CONTROLS_ICONS_A, *CONTROLS_ICONS_B,
        *MEDIA_ICONS_A, *MEDIA_ICONS_B,
    ]
    assert len(all_icons) == 48, f"expected 48 icons, got {len(all_icons)}"

    seen: set[str] = set()
    manifest_entries: list[dict[str, Any]] = []

    for name, meta, comp in all_icons:
        assert name not in seen, f"duplicate icon name: {name}"
        seen.add(name)

        json_path = out_dir / f"{name}.json"
        payload = json.dumps(comp, separators=(",", ":"), ensure_ascii=False)
        json_path.write_text(payload + "\n", encoding="utf-8")

        markers = [m["cm"] for m in comp.get("markers", [])]
        slots = sorted(comp.get("slots", {}).keys())
        manifest_entries.append(
            {
                "name": name,
                "file": f"{name}.json",
                "category": meta["category"],
                "mirror_rtl": bool(meta["mirror_rtl"]),
                "multicolor": bool(meta["multicolor"]),
                "stateful": bool(meta["stateful"]),
                "has_slots": bool(meta["has_slots"]),
                "markers": markers,
                "slots": slots,
                "fps": comp["fr"],
                "frames": comp["op"],
                "size": [comp["w"], comp["h"]],
                "license": "MIT",
            }
        )

    manifest = {
        "pack": "signature",
        "version": "1.0.0",
        "license": "MIT",
        "count": len(manifest_entries),
        "icons": manifest_entries,
    }
    manifest_path = out_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"Generated {len(manifest_entries)} signature Lottie 2.0 icons -> {out_dir}")


if __name__ == "__main__":
    main()
