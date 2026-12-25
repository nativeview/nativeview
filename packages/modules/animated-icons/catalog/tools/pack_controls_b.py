"""Controls, Toggles & Masked-Slash Status pack (16 icons: inverted-alpha mattes, morphs, trim paths, dashes)."""

from __future__ import annotations

import math
from typing import Any

from lottie_kit import (
    EASE_ANTICIPATE,
    EASE_IN,
    EASE_IN_OUT,
    EASE_LINEAR,
    EASE_OUT,
    EASE_POP,
    EASE_SNAP,
    EASE_SPRING,
    anim_scalar,
    anim_vec2,
    bezier_obj,
    el,
    fl,
    gf,
    gloss_gf,
    gr,
    make_comp,
    null_layer,
    rc,
    sh_arc,
    sh_morph,
    sh_static,
    shape_layer,
    specular_pill,
    sr,
    st,
    tm,
)


from lottie_fx import slash_matte_layers

def icon_play_pause() -> dict[str, Any]:
    """Vivid violet/blue rounded play triangle smoothly morphs (`sh_morph`) into twin pause bars!"""
    # Left half of Play triangle (4 vertices) -> Left Pause bar (4 vertices)
    # Play triangle spans x: -6.8..8.8, y: -8.6..8.6; midpoint x = 1.0 -> y = +-4.3
    play_left = bezier_obj([(-6.8, -8.4), (1.0, -4.2), (1.0, 4.2), (-6.8, 8.4)], closed=True)
    pause_left = bezier_obj([(-7.4, -8.4), (-2.2, -8.4), (-2.2, 8.4), (-7.4, 8.4)], closed=True)

    # Right half of Play triangle (4 vertices, slight overlap x=0.8 so zero hairline seam) -> Right Pause bar (4 vertices)
    play_right = bezier_obj([(0.8, -4.3), (8.8, -0.1), (8.8, 0.1), (0.8, 4.3)], closed=True)
    pause_right = bezier_obj([(2.2, -8.4), (7.4, -8.4), (7.4, 8.4), (2.2, 8.4)], closed=True)

    morph_left = sh_morph([
        (0, play_left, EASE_POP),
        (24, pause_left, EASE_LINEAR),
        (38, pause_left, EASE_POP),
        (58, play_left, None),
    ])
    morph_right = sh_morph([
        (0, play_right, EASE_POP),
        (24, pause_right, EASE_LINEAR),
        (38, pause_right, EASE_POP),
        (58, play_right, None),
    ])

    layer = shape_layer(
        ind=1,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (10, (92, 106), EASE_POP),
            (24, (104, 100), EASE_LINEAR),
            (38, (100, 100), EASE_IN_OUT),
            (48, (106, 94), EASE_OUT),
            (60, (100, 100), None),
        ]),
        shapes=[
            gr([
                morph_left,
                st("#6366F1", width=2.2, sid="color.primary"),
                gloss_gf((-7, -8), (7, 8), top_alpha=0.35, bottom_alpha=0.18, bottom_hex="#312E81"),
                fl("#6366F1", sid="color.primary"),
            ]),
            gr([
                morph_right,
                st("#8B5CF6", width=2.2, sid="color.secondary"),
                gloss_gf((-7, -8), (7, 8), top_alpha=0.35, bottom_alpha=0.18, bottom_hex="#4C1D95"),
                fl("#8B5CF6", sid="color.secondary"),
            ]),
        ],
    )

    return make_comp(
        "play-pause",
        layers=[layer],
        slots={
            "color.primary": "#6366F1",
            "color.secondary": "#8B5CF6",
            "color.accent": "#C4B5FD",
            "color.surface": "#EEF2FF",
        },
        stateful=True,
        active_frame=36,
    )


def icon_sun_moon() -> dict[str, Any]:
    """Golden sun with rotating rays transitions into serene indigo crescent moon (inverted-alpha matte!) + tiny stars."""
    # Tiny twinkling stars appear cleanly inside the crescent bay when moon is active!
    stars = shape_layer(
        ind=1,
        shapes=[
            gr(
                [sr((0.0, 0.0), 4, 2.3, 0.7), fl("#FDE047", sid="color.accent")],
                pos=(7.8, -7.0),
                scale=anim_vec2([(0, (0, 0), EASE_LINEAR), (16, (0, 0), EASE_POP), (28, (108, 108), EASE_LINEAR), (38, (100, 100), EASE_IN), (46, (0, 0), None)]),
            ),
            gr(
                [sr((0.0, 0.0), 4, 1.6, 0.5), fl("#E0E7FF", sid="color.surface")],
                pos=(9.4, -2.0),
                scale=anim_vec2([(0, (0, 0), EASE_LINEAR), (20, (0, 0), EASE_POP), (31, (110, 110), EASE_LINEAR), (38, (100, 100), EASE_IN), (46, (0, 0), None)]),
            ),
        ],
    )

    # Inverted-alpha matte circle sweeps in from top-right to carve exact crescent moon!
    crescent_matte = shape_layer(
        ind=2,
        td=1,
        nm="crescent_matte",
        pos=anim_vec2([
            (0, (29.0, 3.0), EASE_POP),
            (24, (20.8, 11.4), EASE_LINEAR),
            (38, (20.8, 11.4), EASE_IN_OUT),
            (58, (29.0, 3.0), None),
        ]),
        shapes=[gr([el((0.0, 0.0), (14.4, 14.4)), fl("#FFFFFF")])],
    )

    # Indigo moon core (fades in as sun scales up into moon disc, carved by crescent_matte!)
    moon_disc = shape_layer(
        ind=3,
        tt=2,
        tp=2,
        scale=anim_vec2([
            (0, (70, 70), EASE_POP),
            (24, (112, 112), EASE_LINEAR),
            (38, (112, 112), EASE_IN_OUT),
            (58, (70, 70), None),
        ]),
        opacity=anim_scalar([
            (0, 0, EASE_OUT),
            (16, 100, EASE_LINEAR),
            (38, 100, EASE_IN),
            (52, 0, None),
        ]),
        shapes=[
            gr([
                el((0.0, 0.0), (15.6, 15.6)),
                gloss_gf((-7, -7), (7, 7), top_alpha=0.32, bottom_alpha=0.20, bottom_hex="#312E81"),
                fl("#6366F1", sid="color.secondary"),
            ])
        ],
    )

    # Golden sun core (also carved cleanly during transition)
    sun_disc = shape_layer(
        ind=4,
        tt=2,
        tp=2,
        scale=anim_vec2([
            (0, (100, 100), EASE_POP),
            (24, (85, 85), EASE_LINEAR),
            (38, (85, 85), EASE_POP),
            (58, (100, 100), None),
        ]),
        opacity=anim_scalar([
            (0, 100, EASE_IN),
            (18, 0, EASE_LINEAR),
            (38, 0, EASE_OUT),
            (54, 100, None),
        ]),
        shapes=[
            gr([
                el((0.0, 0.0), (10.6, 10.6)),
                gloss_gf((-5, -5), (5, 5), top_alpha=0.38, bottom_alpha=0.14, bottom_hex="#B45309"),
                fl("#F59E0B", sid="color.primary"),
            ])
        ],
    )

    # 8 rotating sun rays retracting cleanly as moon arrives!
    ray_items: list[dict[str, Any]] = []
    for k in range(8):
        a = math.radians(k * 45.0)
        ray_items.append(
            sh_static([(math.cos(a) * 7.6, math.sin(a) * 7.6), (math.cos(a) * 10.2, math.sin(a) * 10.2)], closed=False)
        )
    rays = shape_layer(
        ind=5,
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (24, 90, EASE_LINEAR),
            (38, 90, EASE_IN_OUT),
            (60, 0, None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN),
            (16, (40, 40), EASE_LINEAR),
            (38, (40, 40), EASE_POP),
            (56, (100, 100), None),
        ]),
        opacity=anim_scalar([
            (0, 100, EASE_IN),
            (16, 0, EASE_LINEAR),
            (38, 0, EASE_OUT),
            (54, 100, None),
        ]),
        shapes=[gr([*ray_items, st("#FBBF24", width=2.1, sid="color.accent")])],
    )

    return make_comp(
        "sun-moon",
        layers=[stars, crescent_matte, moon_disc, sun_disc, rays],
        slots={
            "color.primary": "#F59E0B",
            "color.secondary": "#6366F1",
            "color.accent": "#FBBF24",
            "color.surface": "#E0E7FF",
        },
        stateful=True,
        active_frame=36,
    )


def icon_copy() -> dict[str, Any]:
    """Twin overlapping sky/indigo sheets slide apart + emerald mini-check draws on front sheet."""
    front = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (18.2, 18.2), EASE_IN_OUT),
            (10, (16.4, 16.4), EASE_POP),
            (24, (19.6, 19.6), EASE_SPRING),
            (46, (18.2, 18.2), None),
        ]),
        shapes=[
            # Emerald mini-check drawing on front card!
            gr([
                sh_static([(-3.0, 0.4), (-0.8, 2.6), (3.4, -2.4)], closed=False),
                tm(
                    start=0.0,
                    end=anim_scalar([
                        (0, 0, EASE_LINEAR),
                        (16, 0, EASE_POP),
                        (30, 100, EASE_LINEAR),
                        (46, 100, EASE_IN),
                        (56, 0, None),
                    ]),
                ),
                st("#10B981", width=2.1, sid="color.accent"),
            ]),
            gr([
                rc((0.0, 0.0), (12.8, 14.6), 2.4),
                st("#3B82F6", width=2.0, sid="color.primary"),
                fl("#EFF6FF", sid="color.surface"),
            ]),
        ],
    )

    back = shape_layer(
        ind=2,
        pos=anim_vec2([
            (0, (13.4, 13.4), EASE_IN_OUT),
            (10, (15.2, 15.2), EASE_POP),
            (24, (12.0, 12.0), EASE_SPRING),
            (46, (13.4, 13.4), None),
        ]),
        shapes=[
            gr([
                rc((0.0, 0.0), (12.8, 14.6), 2.4),
                gloss_gf((-6, -7), (6, 7), top_alpha=0.30, bottom_alpha=0.16, bottom_hex="#312E81"),
                fl("#6366F1", sid="color.secondary"),
            ])
        ],
    )

    return make_comp(
        "copy",
        layers=[front, back],
        slots={
            "color.primary": "#3B82F6",
            "color.secondary": "#6366F1",
            "color.accent": "#10B981",
            "color.surface": "#EFF6FF",
        },
    )


def icon_download() -> dict[str, Any]:
    """Cobalt arrow plunges down into tray with visible dashed motion trail + warm tray bounce."""
    arrow = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 14.0), EASE_IN_OUT),
            (7, (16.0, 12.0), EASE_POP),
            (18, (16.0, 18.4), EASE_SPRING),
            (38, (16.0, 14.0), None),
        ]),
        shapes=[
            gr([
                sh_static([(0.0, -5.4), (0.0, 3.8)], closed=False),
                sh_static([(-4.6, -0.4), (0.0, 4.4), (4.6, -0.4)], closed=False),
                st("#2563EB", width=2.6, sid="color.primary"),
            ])
        ],
    )

    trail = shape_layer(
        ind=2,
        shapes=[
            gr([
                sh_static([(0.0, -10.8), (0.0, -2.0)], closed=False),
                tm(
                    start=anim_scalar([(0, 0, EASE_LINEAR), (14, 0, EASE_OUT), (36, 100, None)]),
                    end=anim_scalar([(0, 0, EASE_LINEAR), (7, 0, EASE_OUT), (19, 100, None)]),
                ),
                st(
                    "#38BDF8",
                    width=2.1,
                    sid="color.accent",
                    dashes=[("d", 1.8), ("g", 2.0), ("o", anim_scalar([(7, 0, EASE_LINEAR), (36, -12, None)]))],
                ),
            ])
        ],
    )

    tray = shape_layer(
        ind=3,
        pos=(16.0, 25.0),
        anchor=(0.0, 9.0),
        scale=anim_vec2([
            (0, (100, 100), EASE_LINEAR),
            (18, (100, 100), EASE_POP),
            (26, (112, 86), EASE_SPRING),
            (40, (100, 100), None),
        ]),
        shapes=[
            gr([
                sh_static([(-9.2, 4.6), (-9.2, 7.6), (-7.4, 9.2), (7.4, 9.2), (9.2, 7.6), (9.2, 4.6)], closed=False),
                st("#3B82F6", width=2.5, sid="color.secondary"),
            ]),
            gr([rc((0.0, 7.2), (17.0, 3.6), 1.4), fl("#DBEAFE", sid="color.surface", opacity=65)]),
        ],
    )

    return make_comp(
        "download",
        layers=[arrow, trail, tray],
        slots={
            "color.primary": "#2563EB",
            "color.secondary": "#3B82F6",
            "color.accent": "#38BDF8",
            "color.surface": "#DBEAFE",
        },
    )


def icon_upload() -> dict[str, Any]:
    """Emerald arrow launches upward out of tray with visible dashed vertical trail."""
    arrow = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 15.2), EASE_IN_OUT),
            (7, (16.0, 17.4), EASE_POP),
            (18, (16.0, 10.6), EASE_SPRING),
            (40, (16.0, 15.2), None),
        ]),
        shapes=[
            gr([
                sh_static([(0.0, 2.8), (0.0, -6.4)], closed=False),
                sh_static([(-4.6, -2.2), (0.0, -6.8), (4.6, -2.2)], closed=False),
                st("#10B981", width=2.6, sid="color.primary"),
            ])
        ],
    )

    trail = shape_layer(
        ind=2,
        shapes=[
            gr([
                sh_static([(0.0, 5.4), (0.0, -2.4)], closed=False),
                tm(
                    start=anim_scalar([(0, 0, EASE_LINEAR), (14, 0, EASE_OUT), (36, 100, None)]),
                    end=anim_scalar([(0, 0, EASE_LINEAR), (7, 0, EASE_OUT), (19, 100, None)]),
                ),
                st(
                    "#34D399",
                    width=2.1,
                    sid="color.accent",
                    dashes=[("d", 1.8), ("g", 2.0), ("o", anim_scalar([(7, 0, EASE_LINEAR), (36, -12, None)]))],
                ),
            ])
        ],
    )

    tray = shape_layer(
        ind=3,
        pos=(16.0, 25.0),
        anchor=(0.0, 9.0),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (9, (110, 88), EASE_POP),
            (22, (96, 104), EASE_OUT),
            (38, (100, 100), None),
        ]),
        shapes=[
            gr([
                sh_static([(-9.2, 4.6), (-9.2, 7.6), (-7.4, 9.2), (7.4, 9.2), (9.2, 7.6), (9.2, 4.6)], closed=False),
                st("#059669", width=2.5, sid="color.secondary"),
            ]),
            gr([rc((0.0, 7.2), (17.0, 3.6), 1.4), fl("#D1FAE5", sid="color.surface", opacity=65)]),
        ],
    )

    return make_comp(
        "upload",
        layers=[arrow, trail, tray],
        slots={
            "color.primary": "#10B981",
            "color.secondary": "#059669",
            "color.accent": "#34D399",
            "color.surface": "#D1FAE5",
        },
    )


def icon_trash() -> dict[str, Any]:
    """Crimson bin lid flips open on right hinge + playful bin wiggle (strictly inside 4..28)."""
    # Lid hinged at right corner (7.6, -4.4) -> canvas (23.6, 12.6), zero top-edge clip!
    lid = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (23.6, 12.6), EASE_POP),
            (18, (23.8, 11.8), EASE_SPRING),
            (36, (23.6, 12.1), EASE_IN_OUT),
            (56, (23.6, 12.6), None),
        ]),
        anchor=(7.6, -4.4),
        rot=anim_scalar([
            (0, 0, EASE_POP),
            (18, 26, EASE_SPRING),
            (36, 20, EASE_IN_OUT),
            (56, 0, None),
        ]),
        shapes=[
            gr([
                rc((0.0, -4.6), (16.2, 2.3), 1.15),
                rc((0.0, -6.7), (5.8, 2.2), 1.1),
                fl("#EF4444", sid="color.primary"),
            ])
        ],
    )

    bin_body = shape_layer(
        ind=2,
        pos=(16.0, 26.2),
        anchor=(0.0, 9.2),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (12, -7, EASE_IN_OUT),
            (24, 6, EASE_IN_OUT),
            (36, -3, EASE_OUT),
            (52, 0, None),
        ]),
        shapes=[
            # Inner vertical ribs
            gr([
                sh_static([(-2.6, -0.4), (-2.2, 6.4)], closed=False),
                sh_static([(2.6, -0.4), (2.2, 6.4)], closed=False),
                st("#991B1B", width=1.8, sid="color.accent"),
            ]),
            # Tapered bin trapezoid
            gr([
                sh_static([(-6.5, -2.8), (6.5, -2.8), (5.4, 8.2), (4.0, 9.2), (-4.0, 9.2), (-5.4, 8.2)], closed=True),
                gloss_gf((-6, -3), (6, 9), top_alpha=0.32, bottom_alpha=0.18, bottom_hex="#991B1B"),
                fl("#F87171", sid="color.secondary"),
            ]),
        ],
    )

    return make_comp(
        "trash",
        layers=[lid, bin_body],
        slots={
            "color.primary": "#EF4444",
            "color.secondary": "#F87171",
            "color.accent": "#991B1B",
            "color.surface": "#FEE2E2",
        },
        stateful=True,
        active_frame=36,
    )


def icon_pin() -> dict[str, Any]:
    """Coral pushpin drops crisply into surface with rosy impact ripple ring."""
    pin = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 15.6), EASE_IN_OUT),
            (9, (16.0, 11.6), EASE_POP),
            (20, (16.0, 17.6), EASE_SPRING),
            (36, (16.0, 16.8), EASE_IN_OUT),
            (58, (16.0, 15.6), None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (9, (94, 108), EASE_POP),
            (20, (110, 90), EASE_SPRING),
            (34, (100, 100), None),
        ]),
        shapes=[
            specular_pill((-2.0, -7.0), (3.4, 1.3), rot=0, opacity=45),
            # Coral pushpin head + flanged collar
            gr([
                rc((0.0, -7.2), (9.6, 3.4), 1.7),
                sh_static([(-3.2, -5.6), (3.2, -5.6), (4.6, 0.2), (-4.6, 0.2)], closed=True),
                rc((0.0, 1.2), (12.8, 3.0), 1.5),
                gloss_gf((-5, -8), (5, 2), top_alpha=0.35, bottom_alpha=0.18, bottom_hex="#9F1239"),
                fl("#F43F5E", sid="color.primary"),
            ]),
            # Steel needle
            gr([
                sh_static([(0.0, 2.6), (0.0, 9.2)], closed=False),
                st("#94A3B8", width=2.2, sid="color.secondary"),
            ]),
        ],
    )

    impact = shape_layer(
        ind=2,
        pos=(16.0, 26.2),
        scale=anim_vec2([
            (0, (20, 20), EASE_LINEAR),
            (18, (20, 20), EASE_OUT),
            (38, (124, 124), None),
        ]),
        opacity=anim_scalar([
            (0, 0, EASE_LINEAR),
            (18, 0, EASE_OUT),
            (24, 95, EASE_OUT),
            (40, 0, None),
        ]),
        shapes=[
            gr([el((0.0, 0.0), (13.6, 4.4)), st("#FB7185", width=2.0, sid="color.accent")]),
        ],
    )

    return make_comp(
        "pin",
        layers=[pin, impact],
        slots={
            "color.primary": "#F43F5E",
            "color.secondary": "#94A3B8",
            "color.accent": "#FDA4AF",
            "color.surface": "#FFF1F2",
        },
        stateful=True,
        active_frame=36,
    )


def icon_sliders() -> dict[str, Any]:
    """3 horizontal tracks with multicolor knobs sliding smoothly in staggered harmony."""
    rows = [
        (1, -6.4, -4.4, 4.8, 0.0, "#3B82F6", "color.primary"),
        (2, 0.0, 4.6, -4.6, 4.0, "#10B981", "color.secondary"),
        (3, 6.4, -2.6, 5.2, 8.0, "#F59E0B", "color.accent"),
    ]
    knob_layers: list[dict[str, Any]] = []
    for ind, ry, x0, x1, delay, color, sid in rows:
        knob_layers.append(
            shape_layer(
                ind=ind,
                pos=anim_vec2([
                    (0, (16.0 + x0, 16.0 + ry), EASE_LINEAR),
                    (delay, (16.0 + x0, 16.0 + ry), EASE_POP),
                    (22 + delay, (16.0 + x1, 16.0 + ry), EASE_LINEAR),
                    (38, (16.0 + x1, 16.0 + ry), EASE_POP),
                    (58, (16.0 + x0, 16.0 + ry), None),
                ]),
                scale=anim_vec2([
                    (0, (100, 100), EASE_LINEAR),
                    (delay, (100, 100), EASE_POP),
                    (12 + delay, (122, 122), EASE_SPRING),
                    (24 + delay, (100, 100), None),
                ]),
                shapes=[
                    gr([el((-0.6, -0.6), (1.4, 1.4)), fl("#FFFFFF", opacity=55)]),
                    gr([
                        el((0.0, 0.0), (5.4, 5.4)),
                        gloss_gf((-2.5, -2.5), (2.5, 2.5), top_alpha=0.35, bottom_alpha=0.16),
                        fl(color, sid=sid),
                    ]),
                ],
            )
        )

    tracks = shape_layer(
        ind=4,
        shapes=[
            gr([
                sh_static([(-9.6, -6.4), (9.6, -6.4)], closed=False),
                sh_static([(-9.6, 0.0), (9.6, 0.0)], closed=False),
                sh_static([(-9.6, 6.4), (9.6, 6.4)], closed=False),
                st("#94A3B8", width=2.2, sid="color.surface"),
            ])
        ],
    )

    return make_comp(
        "sliders",
        layers=[*knob_layers, tracks],
        slots={
            "color.primary": "#3B82F6",
            "color.secondary": "#10B981",
            "color.accent": "#F59E0B",
            "color.surface": "#94A3B8",
        },
        stateful=True,
        active_frame=36,
    )


CONTROLS_ICONS_B: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("play-pause", {"category": "controls", "mirror_rtl": True, "multicolor": True, "stateful": True, "has_slots": True}, icon_play_pause()),
    ("sun-moon", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_sun_moon()),
    ("copy", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_copy()),
    ("download", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_download()),
    ("upload", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_upload()),
    ("trash", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_trash()),
    ("pin", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_pin()),
    ("sliders", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_sliders()),
]
