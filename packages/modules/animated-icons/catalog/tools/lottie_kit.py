"""Deterministic Lottie 2.0 JSON builder kit for the 32x32 Signature Animated Icon Pack.

Every icon uses:
- 32x32 px canvas at 60 fps (`ip: 0`, `op: 60` or `72`), optical live area `4..28`
- Semantic Lottie 2.0 slots: `color.primary`, `color.secondary`, `color.accent`, `color.surface`
- Named markers: `rest`, `action` (plus `active`, `select`, `deselect` for stateful/tab icons)
- Real cubic-bezier spring easing, gradients, dashed strokes, trim paths, and track mattes.
"""

from __future__ import annotations

import math
from typing import Any

# Cubic-bezier easing presets: (ox, oy, ix, iy) -> CSS cubic-bezier(ox, oy, ix, iy)
EASE_LINEAR = (0.0, 0.0, 1.0, 1.0)
EASE_OUT = (0.22, 1.0, 0.36, 1.0)
EASE_IN = (0.55, 0.0, 1.0, 0.45)
EASE_IN_OUT = (0.45, 0.0, 0.55, 1.0)
EASE_POP = (0.34, 1.56, 0.64, 1.0)
EASE_SPRING = (0.28, 1.38, 0.52, 1.0)
EASE_ANTICIPATE = (0.36, 0.0, 0.66, -0.45)
EASE_SNAP = (0.16, 1.0, 0.3, 1.0)


def r3(v: float) -> float | int:
    """Rounds float to 3 decimal places and converts exact integers cleanly."""
    val = round(float(v), 3)
    if val == -0.0:
        val = 0.0
    if val.is_integer():
        return int(val)
    return val


def hex_rgba(hex_str: str, alpha: float = 1.0) -> list[float | int]:
    """Converts `#RRGGBB` to normalized Lottie `[r, g, b, a]` in 0..1."""
    h = hex_str.lstrip("#")
    if len(h) != 6:
        raise ValueError(f"expected 6-digit hex color, got {hex_str!r}")
    r = int(h[0:2], 16) / 255.0
    g = int(h[2:4], 16) / 255.0
    b = int(h[4:6], 16) / 255.0
    return [r3(r), r3(g), r3(b), r3(alpha)]


def hex_rgb(hex_str: str) -> tuple[float, float, float]:
    h = hex_str.lstrip("#")
    return (
        round(int(h[0:2], 16) / 255.0, 3),
        round(int(h[2:4], 16) / 255.0, 3),
        round(int(h[4:6], 16) / 255.0, 3),
    )


def static_val(v: Any, sid: str | None = None) -> dict[str, Any]:
    if isinstance(v, (int, float)):
        k: Any = r3(v)
    elif isinstance(v, (list, tuple)):
        k = [r3(x) for x in v]
    else:
        k = v
    obj: dict[str, Any] = {"a": 0, "k": k}
    if sid:
        obj["sid"] = sid
    return obj


def anim_kfs(
    keyframes: list[tuple[float, Any, tuple[float, float, float, float] | None]],
) -> dict[str, Any]:
    """Builds a Lottie animated property from `[(frame, value, ease_to_next), ...]`.

    The last keyframe's easing is ignored (terminal keyframe).
    """
    if len(keyframes) == 1:
        return static_val(keyframes[0][1])

    out: list[dict[str, Any]] = []
    last_idx = len(keyframes) - 1
    for idx, (t, val, ease) in enumerate(keyframes):
        s_val = [r3(x) for x in val] if isinstance(val, (list, tuple)) else [r3(val)]
        kf: dict[str, Any] = {"t": r3(t), "s": s_val}
        if idx < last_idx:
            ox, oy, ix, iy = ease if ease is not None else EASE_OUT
            kf["o"] = {"x": [r3(ox)], "y": [r3(oy)]}
            kf["i"] = {"x": [r3(ix)], "y": [r3(iy)]}
        out.append(kf)
    return {"a": 1, "k": out}


def anim_scalar(
    keyframes: list[tuple[float, float, tuple[float, float, float, float] | None]],
) -> dict[str, Any]:
    return anim_kfs(keyframes)


def anim_vec2(
    keyframes: list[
        tuple[float, tuple[float, float], tuple[float, float, float, float] | None]
    ],
) -> dict[str, Any]:
    return anim_kfs(keyframes)


def anim_color(
    keyframes: list[tuple[float, str, tuple[float, float, float, float] | None]],
) -> dict[str, Any]:
    return anim_kfs([(t, hex_rgba(c), ease) for (t, c, ease) in keyframes])


def bezier_obj(
    verts: list[tuple[float, float]],
    ins: list[tuple[float, float]] | None = None,
    outs: list[tuple[float, float]] | None = None,
    closed: bool = True,
) -> dict[str, Any]:
    n = len(verts)
    i_pts = ins if ins is not None else [(0.0, 0.0)] * n
    o_pts = outs if outs is not None else [(0.0, 0.0)] * n
    return {
        "c": closed,
        "v": [[r3(x), r3(y)] for (x, y) in verts],
        "i": [[r3(x), r3(y)] for (x, y) in i_pts],
        "o": [[r3(x), r3(y)] for (x, y) in o_pts],
    }


def sh_static(
    verts: list[tuple[float, float]],
    ins: list[tuple[float, float]] | None = None,
    outs: list[tuple[float, float]] | None = None,
    closed: bool = True,
) -> dict[str, Any]:
    return {"ty": "sh", "ks": {"a": 0, "k": bezier_obj(verts, ins, outs, closed)}}


def sh_morph(
    keyframes: list[
        tuple[float, dict[str, Any], tuple[float, float, float, float] | None]
    ],
) -> dict[str, Any]:
    """Builds a keyframed bezier morph shape (`ty: "sh"`). All bezier objects must share vertex count."""
    out: list[dict[str, Any]] = []
    last_idx = len(keyframes) - 1
    for idx, (t, bez, ease) in enumerate(keyframes):
        kf: dict[str, Any] = {"t": r3(t), "s": [bez]}
        if idx < last_idx:
            ox, oy, ix, iy = ease if ease is not None else EASE_IN_OUT
            kf["o"] = {"x": [r3(ox)], "y": [r3(oy)]}
            kf["i"] = {"x": [r3(ix)], "y": [r3(iy)]}
        out.append(kf)
    return {"ty": "sh", "ks": {"a": 1, "k": out}}


def arc_bezier(
    cx: float,
    cy: float,
    rx: float,
    ry: float,
    start_deg: float,
    end_deg: float,
    segments: int = 2,
) -> dict[str, Any]:
    """Generates an exact open cubic-bezier arc (degrees, 0=+X, 90=+Y clockwise)."""
    verts: list[tuple[float, float]] = []
    ins: list[tuple[float, float]] = []
    outs: list[tuple[float, float]] = []
    a0 = math.radians(start_deg)
    a1 = math.radians(end_deg)
    step = (a1 - a0) / segments
    k = (4.0 / 3.0) * math.tan(step / 4.0)
    for s in range(segments + 1):
        a = a0 + s * step
        ca, sa = math.cos(a), math.sin(a)
        vx, vy = cx + rx * ca, cy + ry * sa
        tx, ty = -rx * sa * k, ry * ca * k
        verts.append((vx, vy))
        ins.append((0.0, 0.0) if s == 0 else (-tx, -ty))
        outs.append((0.0, 0.0) if s == segments else (tx, ty))
    return bezier_obj(verts, ins, outs, closed=False)


def sh_arc(
    cx: float,
    cy: float,
    rx: float,
    ry: float,
    start_deg: float,
    end_deg: float,
    segments: int = 2,
) -> dict[str, Any]:
    return {"ty": "sh", "ks": {"a": 0, "k": arc_bezier(cx, cy, rx, ry, start_deg, end_deg, segments)}}


def rc(
    pos: tuple[float, float] | dict[str, Any],
    size: tuple[float, float] | dict[str, Any],
    radius: float | dict[str, Any] = 0.0,
) -> dict[str, Any]:
    return {
        "ty": "rc",
        "p": pos if isinstance(pos, dict) else static_val(pos),
        "s": size if isinstance(size, dict) else static_val(size),
        "r": radius if isinstance(radius, dict) else static_val(radius),
    }


def el(
    pos: tuple[float, float] | dict[str, Any],
    size: tuple[float, float] | dict[str, Any],
) -> dict[str, Any]:
    return {
        "ty": "el",
        "p": pos if isinstance(pos, dict) else static_val(pos),
        "s": size if isinstance(size, dict) else static_val(size),
    }


def sr(
    pos: tuple[float, float],
    points: int,
    outer_r: float | dict[str, Any],
    inner_r: float | dict[str, Any] = 0.0,
    rot: float | dict[str, Any] = 0.0,
    outer_round: float = 0.0,
    inner_round: float = 0.0,
    is_star: bool = True,
) -> dict[str, Any]:
    return {
        "ty": "sr",
        "sy": 1 if is_star else 2,
        "p": static_val(pos),
        "pt": static_val(points),
        "r": rot if isinstance(rot, dict) else static_val(rot),
        "or": outer_r if isinstance(outer_r, dict) else static_val(outer_r),
        "ir": inner_r if isinstance(inner_r, dict) else static_val(inner_r),
        "os": static_val(outer_round),
        "is": static_val(inner_round),
    }


def fl(
    color: str | dict[str, Any],
    opacity: float | dict[str, Any] = 100.0,
    sid: str | None = None,
    rule: int = 1,
) -> dict[str, Any]:
    c_prop = color if isinstance(color, dict) else static_val(hex_rgba(color), sid=sid)
    o_prop = opacity if isinstance(opacity, dict) else static_val(opacity)
    return {"ty": "fl", "c": c_prop, "o": o_prop, "r": rule}


def st(
    color: str | dict[str, Any],
    width: float | dict[str, Any],
    opacity: float | dict[str, Any] = 100.0,
    sid: str | None = None,
    cap: int = 2,
    join: int = 2,
    dashes: list[tuple[str, float | dict[str, Any]]] | None = None,
) -> dict[str, Any]:
    c_prop = color if isinstance(color, dict) else static_val(hex_rgba(color), sid=sid)
    o_prop = opacity if isinstance(opacity, dict) else static_val(opacity)
    w_prop = width if isinstance(width, dict) else static_val(width)
    obj: dict[str, Any] = {
        "ty": "st",
        "c": c_prop,
        "o": o_prop,
        "w": w_prop,
        "lc": cap,
        "lj": join,
        "ml": 4,
    }
    if dashes:
        obj["d"] = [
            {"n": kind, "v": val if isinstance(val, dict) else static_val(val)}
            for kind, val in dashes
        ]
    return obj


def _pack_gradient_stops(
    color_stops: list[tuple[float, str]],
    alpha_stops: list[tuple[float, float]] | None = None,
) -> list[float | int]:
    packed: list[float | int] = []
    for off, hex_c in color_stops:
        r, g, b = hex_rgb(hex_c)
        packed.extend([r3(off), r3(r), r3(g), r3(b)])
    if alpha_stops:
        for off, a in alpha_stops:
            packed.extend([r3(off), r3(a)])
    return packed


def gf(
    start: tuple[float, float],
    end: tuple[float, float],
    color_stops: list[tuple[float, str]],
    alpha_stops: list[tuple[float, float]] | None = None,
    opacity: float | dict[str, Any] = 100.0,
    radial: bool = False,
    highlight_len: float | None = None,
    highlight_angle: float | None = None,
    rule: int = 1,
) -> dict[str, Any]:
    packed = _pack_gradient_stops(color_stops, alpha_stops)
    obj: dict[str, Any] = {
        "ty": "gf",
        "t": 2 if radial else 1,
        "s": static_val(start),
        "e": static_val(end),
        "o": opacity if isinstance(opacity, dict) else static_val(opacity),
        "r": rule,
        "g": {"p": len(color_stops), "k": {"a": 0, "k": packed}},
    }
    if highlight_len is not None:
        obj["h"] = static_val(highlight_len)
    if highlight_angle is not None:
        obj["a"] = static_val(highlight_angle)
    return obj


def gs(
    start: tuple[float, float],
    end: tuple[float, float],
    color_stops: list[tuple[float, str]],
    width: float | dict[str, Any],
    alpha_stops: list[tuple[float, float]] | None = None,
    opacity: float | dict[str, Any] = 100.0,
    radial: bool = False,
    cap: int = 2,
    join: int = 2,
    dashes: list[tuple[str, float | dict[str, Any]]] | None = None,
) -> dict[str, Any]:
    packed = _pack_gradient_stops(color_stops, alpha_stops)
    obj: dict[str, Any] = {
        "ty": "gs",
        "t": 2 if radial else 1,
        "s": static_val(start),
        "e": static_val(end),
        "o": opacity if isinstance(opacity, dict) else static_val(opacity),
        "w": width if isinstance(width, dict) else static_val(width),
        "lc": cap,
        "lj": join,
        "ml": 4,
        "g": {"p": len(color_stops), "k": {"a": 0, "k": packed}},
    }
    if dashes:
        obj["d"] = [
            {"n": kind, "v": val if isinstance(val, dict) else static_val(val)}
            for kind, val in dashes
        ]
    return obj


def tm(
    start: float | dict[str, Any] = 0.0,
    end: float | dict[str, Any] = 100.0,
    offset: float | dict[str, Any] = 0.0,
    mode: int = 1,
) -> dict[str, Any]:
    return {
        "ty": "tm",
        "s": start if isinstance(start, dict) else static_val(start),
        "e": end if isinstance(end, dict) else static_val(end),
        "o": offset if isinstance(offset, dict) else static_val(offset),
        "m": mode,
    }


def make_ks(
    pos: tuple[float, float] | dict[str, Any] = (0.0, 0.0),
    anchor: tuple[float, float] | dict[str, Any] = (0.0, 0.0),
    scale: tuple[float, float] | dict[str, Any] = (100.0, 100.0),
    rot: float | dict[str, Any] = 0.0,
    opacity: float | dict[str, Any] = 100.0,
) -> dict[str, Any]:
    return {
        "a": anchor if isinstance(anchor, dict) else static_val(anchor),
        "p": pos if isinstance(pos, dict) else static_val(pos),
        "s": scale if isinstance(scale, dict) else static_val(scale),
        "r": rot if isinstance(rot, dict) else static_val(rot),
        "o": opacity if isinstance(opacity, dict) else static_val(opacity),
    }


def gr(
    items: list[dict[str, Any]],
    pos: tuple[float, float] | dict[str, Any] = (0.0, 0.0),
    anchor: tuple[float, float] | dict[str, Any] = (0.0, 0.0),
    scale: tuple[float, float] | dict[str, Any] = (100.0, 100.0),
    rot: float | dict[str, Any] = 0.0,
    opacity: float | dict[str, Any] = 100.0,
) -> dict[str, Any]:
    """Lottie shape group. Earlier items in `items` paint ON TOP of later items."""
    tr = {"ty": "tr", **make_ks(pos=pos, anchor=anchor, scale=scale, rot=rot, opacity=opacity)}
    return {"ty": "gr", "it": [*items, tr]}


def gloss_gf(
    start: tuple[float, float] = (-7.0, -8.0),
    end: tuple[float, float] = (7.0, 9.0),
    top_alpha: float = 0.34,
    bottom_alpha: float = 0.16,
    bottom_hex: str = "#0F172A",
) -> dict[str, Any]:
    """Tactile top-left specular gloss + subtle bottom-right depth gradient overlay.

    Place BEFORE the slot-bound base `fl(...)` inside a `gr(...)` so the base color stays
    100% slot-overridable while getting subtle Apple/Telegram surface depth out of the box!
    """
    return gf(
        start=start,
        end=end,
        color_stops=[(0.0, "#FFFFFF"), (0.48, "#FFFFFF"), (1.0, bottom_hex)],
        alpha_stops=[(0.0, top_alpha), (0.48, 0.0), (1.0, bottom_alpha)],
    )


def specular_pill(
    pos: tuple[float, float],
    size: tuple[float, float],
    rot: float = -30.0,
    opacity: float = 48.0,
) -> dict[str, Any]:
    """Tiny crisp white specular highlight pill."""
    r = min(size[0], size[1]) * 0.5
    return gr(
        [rc((0.0, 0.0), size, r), fl("#FFFFFF", opacity=opacity)],
        pos=pos,
        rot=rot,
    )


def burst_rays_group(
    rays: list[tuple[float, float, float]],
    color: str,
    sid: str | None,
    t_start: float,
    t_peak: float,
    t_end: float,
    width: float = 1.6,
) -> list[dict[str, Any]]:
    """Generates staggered radial pop-lines (angle_deg, r_inner, r_outer) using trim paths."""
    groups: list[dict[str, Any]] = []
    for idx, (deg, r0, r1) in enumerate(rays):
        stagger = (idx % 3) * 1.5
        ts = t_start + stagger
        tp = t_peak + stagger
        te = min(t_end + stagger, 59.0)
        rad = math.radians(deg)
        x0, y0 = math.cos(rad) * r0, math.sin(rad) * r0
        x1, y1 = math.cos(rad) * r1, math.sin(rad) * r1
        groups.append(
            gr(
                [
                    sh_static([(x0, y0), (x1, y1)], closed=False),
                    tm(
                        start=anim_scalar(
                            [(0, 0, EASE_LINEAR), (ts, 0, EASE_OUT), (tp, 15, EASE_OUT), (te, 100, None)]
                        ),
                        end=anim_scalar(
                            [(0, 0, EASE_LINEAR), (ts, 0, EASE_POP), (tp, 100, EASE_OUT), (te, 100, None)]
                        ),
                    ),
                    st(color, width=width, sid=sid, opacity=anim_scalar(
                        [(0, 0, EASE_LINEAR), (ts, 0, EASE_OUT), (ts + 2, 100, EASE_LINEAR), (te - 4, 100, EASE_OUT), (te, 0, None)]
                    )),
                ]
            )
        )
    return groups


def shape_layer(
    ind: int,
    shapes: list[dict[str, Any]],
    pos: tuple[float, float] | dict[str, Any] = (16.0, 16.0),
    anchor: tuple[float, float] | dict[str, Any] = (0.0, 0.0),
    scale: tuple[float, float] | dict[str, Any] = (100.0, 100.0),
    rot: float | dict[str, Any] = 0.0,
    opacity: float | dict[str, Any] = 100.0,
    parent: int | None = None,
    ip: float = 0.0,
    op: float = 60.0,
    td: int | None = None,
    tt: int | None = None,
    tp: int | None = None,
    nm: str | None = None,
) -> dict[str, Any]:
    layer: dict[str, Any] = {
        "ty": 4,
        "ind": ind,
        "ip": r3(ip),
        "op": r3(op),
        "st": 0,
        "ks": make_ks(pos=pos, anchor=anchor, scale=scale, rot=rot, opacity=opacity),
        "shapes": shapes,
    }
    if nm:
        layer["nm"] = nm
    if parent is not None:
        layer["parent"] = parent
    if td is not None:
        layer["td"] = td
    if tt is not None:
        layer["tt"] = tt
    if tp is not None:
        layer["tp"] = tp
    return layer


def null_layer(
    ind: int,
    pos: tuple[float, float] | dict[str, Any] = (16.0, 16.0),
    anchor: tuple[float, float] | dict[str, Any] = (0.0, 0.0),
    scale: tuple[float, float] | dict[str, Any] = (100.0, 100.0),
    rot: float | dict[str, Any] = 0.0,
    opacity: float | dict[str, Any] = 100.0,
    parent: int | None = None,
    op: float = 60.0,
    nm: str | None = None,
) -> dict[str, Any]:
    layer: dict[str, Any] = {
        "ty": 3,
        "ind": ind,
        "ip": 0,
        "op": r3(op),
        "st": 0,
        "ks": make_ks(pos=pos, anchor=anchor, scale=scale, rot=rot, opacity=opacity),
    }
    if nm:
        layer["nm"] = nm
    if parent is not None:
        layer["parent"] = parent
    return layer


def make_comp(
    name: str,
    layers: list[dict[str, Any]],
    slots: dict[str, str],
    op: int = 60,
    stateful: bool = False,
    active_frame: int = 36,
) -> dict[str, Any]:
    """Assembles a complete, validated Lottie 2.0 32x32@60fps composition.

    `layers[0]` paints ON TOP; `layers[-1]` paints at the BOTTOM.
    """
    required = ("color.primary", "color.secondary", "color.accent", "color.surface")
    slot_map: dict[str, Any] = {}
    for k in required:
        if k not in slots:
            raise ValueError(f"icon {name!r} missing required slot {k!r}")
        slot_map[k] = {"p": static_val(hex_rgba(slots[k]))}
    for k, hex_c in slots.items():
        if k not in slot_map:
            slot_map[k] = {"p": static_val(hex_rgba(hex_c))}

    markers: list[dict[str, Any]] = [
        {"cm": "rest", "tm": 0, "dr": 1},
        {"cm": "action", "tm": 0, "dr": op},
    ]
    if stateful:
        markers.extend(
            [
                {"cm": "active", "tm": active_frame, "dr": 1},
                {"cm": "select", "tm": 0, "dr": active_frame},
                {"cm": "deselect", "tm": active_frame, "dr": op - active_frame},
            ]
        )

    return {
        "v": "5.12.0",
        "nm": name,
        "fr": 60,
        "ip": 0,
        "op": op,
        "w": 32,
        "h": 32,
        "markers": markers,
        "slots": slot_map,
        "layers": layers,
    }


