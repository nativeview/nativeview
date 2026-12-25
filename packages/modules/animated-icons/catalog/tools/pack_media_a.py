"""Productivity, Media & Developer Craft pack (10 multicolor icons)."""

from __future__ import annotations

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


def icon_refresh() -> dict[str, Any]:
    """Azure circular arrow spins 360° with dynamic trim-path snap."""
    spinner = shape_layer(
        ind=1,
        rot=anim_scalar([
            (0, 0, EASE_ANTICIPATE),
            (8, -18, EASE_POP),
            (46, 360, EASE_OUT),
            (60, 360, None),
        ]),
        shapes=[
            # Soft trailing cyan accent arc
            gr([
                sh_arc(0.0, 0.0, 8.6, 8.6, 52, 315, segments=3),
                tm(
                    start=anim_scalar([(0, 0, EASE_IN_OUT), (22, 28, EASE_OUT), (46, 0, None)]),
                    end=100.0,
                ),
                st("#0EA5E9", width=2.7, sid="color.primary"),
            ]),
            # Crisp clockwise tangent arrowhead at 315 deg -> (6.08, -6.08)
            gr([
                sh_static([(3.0, -5.6), (6.5, -5.6), (6.5, -9.1)], closed=False),
                st("#0284C7", width=2.5, sid="color.secondary"),
            ]),
            # Subtle inner highlight ring
            gr([
                el((0.0, 0.0), (5.0, 5.0)),
                fl("#7DD3FC", sid="color.accent", opacity=anim_scalar([(0, 0, EASE_OUT), (22, 65, EASE_OUT), (46, 0, None)])),
            ]),
        ],
    )

    return make_comp(
        "refresh",
        layers=[spinner],
        slots={
            "color.primary": "#0EA5E9",
            "color.secondary": "#0284C7",
            "color.accent": "#7DD3FC",
            "color.surface": "#E0F2FE",
        },
    )


def icon_link() -> dict[str, Any]:
    """Interlocking blue/teal chain links click together with golden sparkle glint."""
    # Glint flashes at interlock center when links click back!
    glint = shape_layer(
        ind=1,
        scale=anim_vec2([
            (0, (0, 0), EASE_LINEAR),
            (22, (0, 0), EASE_POP),
            (32, (115, 115), EASE_OUT),
            (46, (0, 0), None),
        ]),
        rot=anim_scalar([(22, 0, EASE_OUT), (46, 90, None)]),
        shapes=[
            gr([sr((0.0, 0.0), 4, 3.6, 1.0), fl("#FBBF24", sid="color.accent")]),
        ],
    )

    # Top-right blue link (angled -45 deg)
    top_link = shape_layer(
        ind=2,
        pos=anim_vec2([
            (0, (19.0, 13.0), EASE_IN_OUT),
            (12, (20.8, 11.2), EASE_POP),
            (26, (18.6, 13.4), EASE_SPRING),
            (42, (19.0, 13.0), None),
        ]),
        rot=-45,
        shapes=[
            gr([
                rc((0.0, 0.0), (11.2, 6.2), 3.1),
                st("#3B82F6", width=2.5, sid="color.primary"),
            ])
        ],
    )

    # Bottom-left teal link (angled -45 deg)
    bot_link = shape_layer(
        ind=3,
        pos=anim_vec2([
            (0, (13.0, 19.0), EASE_IN_OUT),
            (12, (11.2, 20.8), EASE_POP),
            (26, (13.4, 18.6), EASE_SPRING),
            (42, (13.0, 19.0), None),
        ]),
        rot=-45,
        shapes=[
            gr([
                rc((0.0, 0.0), (11.2, 6.2), 3.1),
                st("#14B8A6", width=2.5, sid="color.secondary"),
            ])
        ],
    )

    return make_comp(
        "link",
        layers=[glint, top_link, bot_link],
        slots={
            "color.primary": "#3B82F6",
            "color.secondary": "#14B8A6",
            "color.accent": "#FBBF24",
            "color.surface": "#E0F2FE",
        },
    )


def icon_shield_check() -> dict[str, Any]:
    """Emerald gradient shield pulses + crisp white checkmark draws in via trim path."""
    # Heraldic shield spanning x: -8.6..8.6, y: -9.8..10.2
    shield_v = [
        (0.0, -9.8),
        (8.6, -6.2),
        (8.2, 1.4),
        (0.0, 10.2),
        (-8.2, 1.4),
        (-8.6, -6.2),
    ]
    shield_i = [(0, 0), (-1.4, -0.6), (0.2, -2.6), (4.6, -2.0), (-0.4, 2.8), (1.4, -0.6)]
    shield_o = [(0, 0), (0.0, 2.4), (-0.4, 3.0), (-4.6, -2.0), (0.2, -2.6), (0.0, 2.4)]

    root = null_layer(
        ind=10,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (90, 92), EASE_POP),
            (22, (110, 110), EASE_SPRING),
            (38, (100, 100), None),
        ]),
    )

    check = shape_layer(
        ind=1,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                sh_static([(-4.0, 0.2), (-1.0, 3.4), (4.4, -3.0)], closed=False),
                tm(
                    start=0.0,
                    end=anim_scalar([
                        (0, 100, EASE_IN),
                        (7, 0, EASE_SNAP),
                        (13, 0, EASE_POP),
                        (30, 100, EASE_LINEAR),
                        (60, 100, None),
                    ]),
                ),
                st("#FFFFFF", width=2.5, sid="color.surface"),
            ])
        ],
    )

    shield = shape_layer(
        ind=2,
        parent=10,
        pos=(0, 0),
        shapes=[
            specular_pill((-3.4, -5.2), (4.0, 1.5), rot=-20, opacity=42),
            gr([
                sh_static(shield_v, shield_i, shield_o, closed=True),
                st("#059669", width=1.4, sid="color.secondary"),
                gf((-6, -9), (6, 9), [(0.0, "#34D399"), (1.0, "#059669")], alpha_stops=[(0.0, 0.55), (1.0, 0.55)]),
                fl("#10B981", sid="color.primary"),
            ]),
        ],
    )

    return make_comp(
        "shield-check",
        layers=[check, shield, root],
        slots={
            "color.primary": "#10B981",
            "color.secondary": "#059669",
            "color.accent": "#34D399",
            "color.surface": "#FFFFFF",
        },
    )


def icon_clock() -> dict[str, Any]:
    """Sky clock face with minute hand sweeping 360° & hour hand ticking smoothly."""
    center_dot = shape_layer(
        ind=1,
        shapes=[gr([el((0.0, 0.0), (2.6, 2.6)), fl("#F43F5E", sid="color.accent")])],
    )

    minute_hand = shape_layer(
        ind=2,
        rot=anim_scalar([
            (0, 0, EASE_ANTICIPATE),
            (8, -14, EASE_POP),
            (46, 360, EASE_OUT),
            (60, 360, None),
        ]),
        shapes=[
            gr([sh_static([(0.0, 0.0), (0.0, -6.2)], closed=False), st("#F43F5E", width=2.0, sid="color.accent")]),
        ],
    )

    hour_hand = shape_layer(
        ind=3,
        rot=anim_scalar([
            (0, 90, EASE_IN_OUT),
            (38, 120, EASE_SPRING),
            (52, 90, None),
        ]),
        shapes=[
            gr([sh_static([(0.0, 0.0), (0.0, -4.4)], closed=False), st("#1D4ED8", width=2.3, sid="color.secondary")]),
        ],
    )

    face = shape_layer(
        ind=4,
        scale=anim_vec2([(0, (100, 100), EASE_POP), (16, (106, 106), EASE_SPRING), (34, (100, 100), None)]),
        shapes=[
            # Cardinal hour ticks
            gr([
                el((0.0, -7.8), (1.3, 1.3)),
                el((7.8, 0.0), (1.3, 1.3)),
                el((0.0, 7.8), (1.3, 1.3)),
                el((-7.8, 0.0), (1.3, 1.3)),
                fl("#0284C7", sid="color.primary", opacity=65),
            ]),
            gr([
                el((0.0, 0.0), (20.4, 20.4)),
                st("#0EA5E9", width=2.3, sid="color.primary"),
                fl("#F0F9FF", sid="color.surface"),
            ]),
        ],
    )

    return make_comp(
        "clock",
        layers=[center_dot, minute_hand, hour_hand, face],
        slots={
            "color.primary": "#0EA5E9",
            "color.secondary": "#1D4ED8",
            "color.accent": "#F43F5E",
            "color.surface": "#F0F9FF",
        },
    )


def icon_tag() -> dict[str, Any]:
    """Violet/magenta price tag swings from its top-left ring hole with golden glint."""
    # Tag body anchored at its ring hole (-5.4, -5.4) -> canvas (10.6, 10.6)
    tag_v = [(-8.6, -8.6), (-1.2, -8.6), (9.0, 1.6), (1.6, 9.0), (-8.6, -1.2)]

    glint = shape_layer(
        ind=1,
        pos=(23.2, 11.4),
        scale=anim_vec2([
            (0, (0, 0), EASE_LINEAR),
            (14, (0, 0), EASE_POP),
            (24, (118, 118), EASE_OUT),
            (40, (0, 0), None),
        ]),
        rot=anim_scalar([(14, 0, EASE_OUT), (40, 90, None)]),
        shapes=[gr([sr((0.0, 0.0), 4, 3.0, 0.9), fl("#FDE047", sid="color.accent")])],
    )

    tag = shape_layer(
        ind=2,
        pos=(10.6, 10.6),
        anchor=(-5.4, -5.4),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (10, 16, EASE_IN_OUT),
            (22, -12, EASE_IN_OUT),
            (34, 6, EASE_OUT),
            (46, -2, EASE_OUT),
            (60, 0, None),
        ]),
        shapes=[
            # Crisp white ring hole
            gr([el((-5.2, -5.2), (3.0, 3.0)), fl("#FFFFFF", sid="color.surface")]),
            specular_pill((0.2, -1.8), (4.8, 1.5), rot=45, opacity=40),
            gr([
                sh_static(tag_v, closed=True),
                gf((-8, -8), (8, 8), [(0.0, "#A855F7"), (1.0, "#EC4899")], alpha_stops=[(0.0, 0.65), (1.0, 0.65)]),
                fl("#A855F7", sid="color.primary"),
            ]),
        ],
    )

    return make_comp(
        "tag",
        layers=[glint, tag],
        slots={
            "color.primary": "#A855F7",
            "color.secondary": "#EC4899",
            "color.accent": "#FDE047",
            "color.surface": "#FFFFFF",
        },
    )


MEDIA_ICONS_A: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("refresh", {"category": "productivity", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_refresh()),
    ("link", {"category": "productivity", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_link()),
    ("shield-check", {"category": "productivity", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_shield_check()),
    ("clock", {"category": "productivity", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_clock()),
    ("tag", {"category": "productivity", "mirror_rtl": True, "multicolor": True, "stateful": False, "has_slots": True}, icon_tag()),
]
