"""Navigation / Dual-State Tab Bar pack (12 icons: rest outline/muted -> select -> active multicolor -> deselect)."""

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
    el,
    fl,
    gf,
    gloss_gf,
    gr,
    make_comp,
    null_layer,
    rc,
    sh_arc,
    sh_static,
    shape_layer,
    specular_pill,
    sr,
    st,
    tm,
)


from lottie_fx import active_fill_opacity, active_stroke_opacity

def icon_home() -> dict[str, Any]:
    """Warm coral roof + sunny house body + cozy door bounce."""
    # House body (below roof): x -7.2..7.2, y -1.5..9.2
    body_v = [(-7.2, -1.6), (0.0, -7.8), (7.2, -1.6), (7.2, 7.2), (5.2, 9.2), (-5.2, 9.2), (-7.2, 7.2)]
    body_i = [(0, 0), (0, 0), (0, 0), (0, 0), (1.2, 0), (0, 0), (0, 1.2)]
    body_o = [(0, 0), (0, 0), (0, 0), (0, 1.2), (0, 0), (-1.2, 0), (0, 0)]

    root = null_layer(
        ind=10,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (7, (108, 90), EASE_POP),
            (20, (96, 106), EASE_SPRING),
            (36, (100, 100), EASE_LINEAR),
            (46, (100, 100), EASE_OUT),
            (60, (100, 100), None),
        ]),
    )

    roof = shape_layer(
        ind=1,
        parent=10,
        pos=anim_vec2([
            (0, (0.0, 0.0), EASE_IN_OUT),
            (7, (0.0, 0.8), EASE_POP),
            (18, (0.0, -2.0), EASE_SPRING),
            (32, (0.0, 0.0), EASE_LINEAR),
            (60, (0.0, 0.0), None),
        ]),
        shapes=[
            gr([
                sh_static([(-9.6, -0.6), (0.0, -9.2), (9.6, -0.6)], closed=False),
                st("#F43F5E", width=2.8, sid="color.primary"),
            ])
        ],
    )

    door = shape_layer(
        ind=2,
        parent=10,
        pos=(0.0, 9.2),
        anchor=(0.0, 4.0),
        scale=anim_vec2([
            (0, (100, 86), EASE_POP),
            (22, (108, 110), EASE_SPRING),
            (36, (100, 100), EASE_IN_OUT),
            (58, (100, 86), None),
        ]),
        shapes=[
            gr([
                rc((0.0, 0.2), (4.6, 7.6), 2.0),
                fl("#9A3412", sid="color.accent"),
            ]),
            gr([el((1.0, 0.8), (1.0, 1.0)), fl("#FEF3C7", sid="color.surface")]),
        ],
    )

    body = shape_layer(
        ind=3,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                sh_static(body_v, body_i, body_o, closed=True),
                st("#F59E0B", width=2.0, sid="color.secondary", opacity=active_stroke_opacity()),
                gloss_gf((-6, -6), (6, 9), top_alpha=0.32, bottom_alpha=0.14, bottom_hex="#B45309"),
                fl("#FBBF24", sid="color.secondary", opacity=active_fill_opacity()),
            ])
        ],
    )

    return make_comp(
        "home",
        layers=[roof, door, body, root],
        slots={
            "color.primary": "#F43F5E",
            "color.secondary": "#FBBF24",
            "color.accent": "#9A3412",
            "color.surface": "#FEF3C7",
        },
        stateful=True,
        active_frame=36,
    )


def icon_chats() -> dict[str, Any]:
    """Dual overlapping blue/cyan speech bubbles with staggered typing dots ripple."""
    # Typing dots inside front bubble (blue at rest outline, crisp white on filled active!)
    dots_shapes: list[dict[str, Any]] = []
    for idx, dx in enumerate((-3.2, 0.0, 3.2)):
        stagger = idx * 3.5
        dot_pos = anim_vec2([
            (0, (dx, -1.6), EASE_LINEAR),
            (8 + stagger, (dx, -1.6), EASE_POP),
            (16 + stagger, (dx, -3.6), EASE_SPRING),
            (26 + stagger, (dx, -1.6), EASE_LINEAR),
            (60, (dx, -1.6), None),
        ])
        dots_shapes.append(
            gr(
                [
                    el((0.0, 0.0), (1.8, 1.8)),
                    fl("#FFFFFF", sid="color.surface", opacity=active_fill_opacity()),
                    fl("#2563EB", sid="color.primary", opacity=active_stroke_opacity()),
                ],
                pos=dot_pos,
            )
        )

    front = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (14.2, 14.8), EASE_IN_OUT),
            (8, (14.2, 15.6), EASE_POP),
            (20, (13.6, 13.8), EASE_SPRING),
            (36, (14.0, 14.4), EASE_IN_OUT),
            (60, (14.2, 14.8), None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_POP),
            (18, (108, 106), EASE_SPRING),
            (36, (102, 102), EASE_OUT),
            (60, (100, 100), None),
        ]),
        shapes=[
            *dots_shapes,
            gr([
                rc((0.0, -1.5), (14.8, 11.2), 4.8),
                st("#3B82F6", width=2.0, sid="color.primary", opacity=active_stroke_opacity()),
                gloss_gf((-6, -6), (6, 4), top_alpha=0.34, bottom_alpha=0.14, bottom_hex="#1D4ED8"),
                fl("#3B82F6", sid="color.primary", opacity=active_fill_opacity()),
            ]),
            # Front bubble little tail bottom-left
            gr([
                sh_static([(-5.2, 3.4), (-7.0, 6.2), (-2.4, 3.8)], closed=True),
                fl("#3B82F6", sid="color.primary", opacity=active_fill_opacity()),
            ]),
        ],
    )

    back = shape_layer(
        ind=2,
        pos=anim_vec2([
            (0, (19.0, 19.6), EASE_IN_OUT),
            (10, (19.6, 20.4), EASE_POP),
            (24, (20.2, 19.2), EASE_SPRING),
            (38, (19.6, 19.6), EASE_IN_OUT),
            (60, (19.0, 19.6), None),
        ]),
        shapes=[
            gr([
                rc((0.0, 0.0), (12.4, 9.4), 4.0),
                st("#06B6D4", width=1.9, sid="color.secondary", opacity=active_stroke_opacity()),
                gloss_gf((-5, -4), (5, 4), top_alpha=0.32, bottom_alpha=0.14, bottom_hex="#0E7490"),
                fl("#06B6D4", sid="color.secondary", opacity=anim_scalar([
                    (0, 30, EASE_OUT),
                    (18, 95, EASE_LINEAR),
                    (38, 95, EASE_IN_OUT),
                    (56, 30, None),
                ])),
            ]),
            gr([
                sh_static([(3.6, 3.8), (6.0, 6.0), (1.8, 4.2)], closed=True),
                fl("#06B6D4", sid="color.secondary", opacity=anim_scalar([
                    (0, 30, EASE_OUT),
                    (18, 95, EASE_LINEAR),
                    (38, 95, EASE_IN_OUT),
                    (56, 30, None),
                ])),
            ]),
        ],
    )

    return make_comp(
        "chats",
        layers=[front, back],
        slots={
            "color.primary": "#3B82F6",
            "color.secondary": "#06B6D4",
            "color.accent": "#38BDF8",
            "color.surface": "#FFFFFF",
        },
        stateful=True,
        active_frame=36,
    )


def icon_search() -> dict[str, Any]:
    """Cobalt magnifying glass lens scans & glints with playful handle wiggle."""
    root = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 16.0), EASE_IN_OUT),
            (10, (14.4, 15.2), EASE_IN_OUT),
            (22, (17.4, 14.8), EASE_SPRING),
            (36, (16.0, 16.0), EASE_LINEAR),
            (60, (16.0, 16.0), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (10, -14, EASE_POP),
            (22, 12, EASE_SPRING),
            (36, 0, EASE_LINEAR),
            (46, 0, EASE_OUT),
            (60, 0, None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_POP),
            (20, (108, 108), EASE_SPRING),
            (36, (102, 102), EASE_OUT),
            (60, (100, 100), None),
        ]),
        shapes=[
            # White specular arc glint inside lens
            gr(
                [
                    sh_arc(-1.8, -1.8, 4.2, 4.2, 205, 255, segments=1),
                    st("#FFFFFF", width=1.6, sid="color.surface", opacity=anim_scalar([
                        (0, 45, EASE_OUT),
                        (18, 95, EASE_LINEAR),
                        (38, 95, EASE_OUT),
                        (56, 45, None),
                    ])),
                ]
            ),
            # Handle
            gr([
                sh_static([(3.6, 3.6), (8.6, 8.6)], closed=False),
                st("#1D4ED8", width=3.1, sid="color.accent"),
            ]),
            # Cobalt lens ring + cyan glass fill
            gr([
                el((-1.8, -1.8), (13.4, 13.4)),
                st("#2563EB", width=2.5, sid="color.primary"),
                gloss_gf((-7, -7), (4, 4), top_alpha=0.35, bottom_alpha=0.14, bottom_hex="#0284C7"),
                fl("#38BDF8", sid="color.secondary", opacity=active_fill_opacity()),
            ]),
        ],
    )

    return make_comp(
        "search",
        layers=[root],
        slots={
            "color.primary": "#2563EB",
            "color.secondary": "#38BDF8",
            "color.accent": "#1D4ED8",
            "color.surface": "#FFFFFF",
        },
        stateful=True,
        active_frame=36,
    )


def icon_bell() -> dict[str, Any]:
    """Golden bell rings with damped pendulum swing + lagged clapper + coral notification dot pop."""
    # Bell dome centered around (0, 0), pivot at top (0, -8.8)
    dome_v = [
        (0.0, -8.2),
        (6.4, -2.4),
        (8.4, 5.2),
        (-8.4, 5.2),
        (-6.4, -2.4),
    ]
    dome_i = [(-3.8, 0.0), (0.0, -3.2), (-0.8, -1.6), (0.0, 0.0), (0.0, 3.2)]
    dome_o = [(3.8, 0.0), (0.0, 3.2), (0.0, 0.0), (0.8, -1.6), (0.0, -3.2)]

    # Coral notification dot pops top-right
    badge = shape_layer(
        ind=1,
        pos=(22.8, 8.6),
        scale=anim_vec2([
            (0, (0, 0), EASE_LINEAR),
            (10, (0, 0), EASE_POP),
            (22, (118, 118), EASE_SPRING),
            (36, (100, 100), EASE_LINEAR),
            (42, (100, 100), EASE_IN),
            (54, (0, 0), None),
        ]),
        shapes=[
            gr([el((0.0, 0.0), (5.2, 5.2)), fl("#F43F5E", sid="color.accent")]),
            gr([el((-0.6, -0.6), (1.4, 1.4)), fl("#FFFFFF", opacity=60)]),
        ],
    )

    bell_body = shape_layer(
        ind=2,
        pos=(16.0, 7.6),
        anchor=(0.0, -8.4),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (7, -18, EASE_IN_OUT),
            (15, 16, EASE_IN_OUT),
            (23, -10, EASE_IN_OUT),
            (30, 5, EASE_OUT),
            (36, 0, EASE_LINEAR),
            (60, 0, None),
        ]),
        shapes=[
            specular_pill((-3.2, -3.6), (1.6, 4.0), rot=14, opacity=48),
            # Top knob
            gr([el((0.0, -9.0), (3.0, 3.0)), fl("#D97706", sid="color.secondary")]),
            # Bell body
            gr([
                sh_static(dome_v, dome_i, dome_o, closed=True),
                st("#F59E0B", width=2.0, sid="color.primary", opacity=active_stroke_opacity()),
                gloss_gf((-6, -7), (6, 5), top_alpha=0.35, bottom_alpha=0.18, bottom_hex="#B45309"),
                fl("#F59E0B", sid="color.primary", opacity=active_fill_opacity()),
            ]),
            # Bottom lip bar
            gr([rc((0.0, 5.4), (18.0, 2.2), 1.1), fl("#F59E0B", sid="color.primary")]),
        ],
    )

    # Lagged swinging clapper!
    clapper = shape_layer(
        ind=3,
        pos=(16.0, 7.6),
        anchor=(0.0, -8.4),
        rot=anim_scalar([
            (0, 0, EASE_LINEAR),
            (3, 0, EASE_IN_OUT),
            (10, -22, EASE_IN_OUT),
            (18, 20, EASE_IN_OUT),
            (26, -12, EASE_IN_OUT),
            (34, 4, EASE_OUT),
            (40, 0, None),
        ]),
        shapes=[
            gr([el((0.0, 7.8), (4.6, 4.6)), fl("#D97706", sid="color.secondary")]),
        ],
    )

    return make_comp(
        "bell",
        layers=[badge, bell_body, clapper],
        slots={
            "color.primary": "#F59E0B",
            "color.secondary": "#D97706",
            "color.accent": "#F43F5E",
            "color.surface": "#FEF3C7",
        },
        stateful=True,
        active_frame=36,
    )


def icon_explore() -> dict[str, Any]:
    """Emerald/blue compass dial with red/white needle spinning & settling north-east."""
    needle = shape_layer(
        ind=1,
        rot=anim_scalar([
            (0, 45, EASE_ANTICIPATE),
            (8, 22, EASE_POP),
            (26, 422, EASE_SPRING),
            (36, 405, EASE_LINEAR),
            (44, 405, EASE_IN_OUT),
            (60, 45, None),
        ]),
        shapes=[
            # Center pin
            gr([el((0.0, 0.0), (2.4, 2.4)), fl("#0F172A")]),
            # North red tip
            gr([sh_static([(0.0, -6.4), (2.4, 0.0), (-2.4, 0.0)], closed=True), fl("#EF4444", sid="color.accent")]),
            # South crisp white/light tip
            gr([sh_static([(0.0, 6.4), (2.4, 0.0), (-2.4, 0.0)], closed=True), fl("#F8FAFC", sid="color.surface")]),
        ],
    )

    dial = shape_layer(
        ind=2,
        scale=anim_vec2([
            (0, (100, 100), EASE_POP),
            (18, (107, 107), EASE_SPRING),
            (36, (100, 100), None),
        ]),
        shapes=[
            # Subtle cardinal dots
            gr([
                el((0.0, -8.2), (1.3, 1.3)),
                el((8.2, 0.0), (1.3, 1.3)),
                el((0.0, 8.2), (1.3, 1.3)),
                el((-8.2, 0.0), (1.3, 1.3)),
                fl("#F8FAFC", sid="color.surface", opacity=75),
            ]),
            gr([
                el((0.0, 0.0), (20.4, 20.4)),
                st("#0EA5E9", width=2.2, sid="color.primary"),
                gf((-8, -8), (8, 8), [(0.0, "#38BDF8"), (1.0, "#10B981")], opacity=active_fill_opacity()),
                fl("#10B981", sid="color.secondary", opacity=active_fill_opacity()),
            ]),
        ],
    )

    return make_comp(
        "explore",
        layers=[needle, dial],
        slots={
            "color.primary": "#0EA5E9",
            "color.secondary": "#10B981",
            "color.accent": "#EF4444",
            "color.surface": "#F8FAFC",
        },
        stateful=True,
        active_frame=36,
    )


def icon_folder() -> dict[str, Any]:
    """Amber folder tab flips open revealing peeking crisp white/blue document sheet."""
    # Front flap (slightly squashes & tilts open)
    front_flap = shape_layer(
        ind=1,
        pos=(16.0, 24.4),
        anchor=(0.0, 8.4),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (14, (105, 86), EASE_SPRING),
            (36, (103, 90), EASE_IN_OUT),
            (58, (100, 100), None),
        ]),
        shapes=[
            specular_pill((-4.8, -0.6), (5.2, 1.4), rot=0, opacity=40),
            gr([
                rc((0.0, 2.4), (20.2, 12.6), 2.8),
                st("#F59E0B", width=2.0, sid="color.primary", opacity=active_stroke_opacity()),
                gloss_gf((-9, -4), (9, 8), top_alpha=0.34, bottom_alpha=0.18, bottom_hex="#B45309"),
                fl("#F59E0B", sid="color.primary", opacity=active_fill_opacity()),
            ]),
        ],
    )

    # Peeking crisp white document with blue text lines (tucked lower at rest, peeks vibrantly at active)
    doc = shape_layer(
        ind=2,
        pos=anim_vec2([
            (0, (16.0, 17.8), EASE_POP),
            (18, (16.0, 11.4), EASE_SPRING),
            (36, (16.0, 12.2), EASE_IN_OUT),
            (56, (16.0, 17.8), None),
        ]),
        opacity=anim_scalar([
            (0, 30, EASE_OUT),
            (12, 100, EASE_LINEAR),
            (40, 100, EASE_IN_OUT),
            (56, 30, None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_POP),
            (18, -4, EASE_SPRING),
            (36, -2, EASE_IN_OUT),
            (56, 0, None),
        ]),
        shapes=[
            gr([rc((0.0, -2.2), (8.2, 1.4), 0.7), fl("#3B82F6", sid="color.accent")]),
            gr([rc((-1.4, 0.2), (5.4, 1.3), 0.65), fl("#93C5FD", opacity=85)]),
            gr([
                rc((0.0, 0.0), (14.4, 11.2), 2.0),
                st("#CBD5E1", width=1.1),
                fl("#F8FAFC", sid="color.surface"),
            ]),
        ],
    )

    # Back folder tab body
    back_v = [(-8.2, -8.8), (-2.2, -8.8), (0.0, -6.2), (8.2, -6.2), (10.0, -4.4), (10.0, 6.4), (8.2, 8.2), (-8.2, 8.2), (-10.0, 6.4), (-10.0, -7.0)]
    back = shape_layer(
        ind=3,
        shapes=[
            gr([
                sh_static(back_v, closed=True),
                st("#D97706", width=1.8, sid="color.secondary", opacity=active_stroke_opacity()),
                fl("#D97706", sid="color.secondary", opacity=anim_scalar([
                    (0, 35, EASE_OUT),
                    (16, 100, EASE_LINEAR),
                    (38, 100, EASE_IN_OUT),
                    (56, 35, None),
                ])),
            ])
        ],
    )

    return make_comp(
        "folder",
        layers=[front_flap, doc, back],
        slots={
            "color.primary": "#F59E0B",
            "color.secondary": "#D97706",
            "color.accent": "#3B82F6",
            "color.surface": "#F8FAFC",
        },
        stateful=True,
        active_frame=36,
    )


NAV_ICONS_A: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("home", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_home()),
    ("chats", {"category": "navigation", "mirror_rtl": True, "multicolor": True, "stateful": True, "has_slots": True}, icon_chats()),
    ("search", {"category": "navigation", "mirror_rtl": True, "multicolor": True, "stateful": True, "has_slots": True}, icon_search()),
    ("bell", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_bell()),
    ("explore", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_explore()),
    ("folder", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_folder()),
]
