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


def icon_mail() -> dict[str, Any]:
    """Coral/cream envelope flap opens cleanly from sealed rest and reveals rising notification card."""
    # Front-closed flap (visible ONLY while closed: frames 0..8 and 50..60 -> seals envelope 100%!)
    flap_front = shape_layer(
        ind=1,
        pos=(16.0, 12.6),
        anchor=(0.0, -3.4),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN),
            (8, (100, 0), EASE_LINEAR),
            (50, (100, 0), EASE_OUT),
            (58, (100, 100), None),
        ]),
        opacity=anim_scalar([
            (0, 100, EASE_LINEAR),
            (7.5, 100, EASE_LINEAR),
            (8.5, 0, EASE_LINEAR),
            (49.5, 0, EASE_LINEAR),
            (50.5, 100, None),
        ]),
        shapes=[
            gr([
                sh_static([(-9.8, -3.4), (9.8, -3.4), (0.0, 3.6)], closed=True),
                gloss_gf((-9, -3), (9, 3), top_alpha=0.28, bottom_alpha=0.14, bottom_hex="#BE123C"),
                fl("#FB7185", sid="color.secondary"),
            ])
        ],
    )

    # Front envelope pocket (lower fold)
    pocket = shape_layer(
        ind=2,
        shapes=[
            gr([
                sh_static([(-9.8, -3.4), (0.0, 3.0), (9.8, -3.4), (9.8, 7.6), (7.6, 9.6), (-7.6, 9.6), (-9.8, 7.6)], closed=True),
                gloss_gf((-9, -2), (9, 9), top_alpha=0.25, bottom_alpha=0.18, bottom_hex="#9F1239"),
                fl("#F43F5E", sid="color.primary"),
            ])
        ],
    )

    # Alpha-matte window keeping card strictly above envelope bottom!
    card_matte = shape_layer(
        ind=3,
        td=1,
        nm="mail_card_matte",
        shapes=[gr([rc((0.0, -3.6), (17.0, 15.6), 0.0), fl("#FFFFFF")])],
    )

    # Rising cream notification card with emerald notification dot (hidden when sealed!)
    card = shape_layer(
        ind=4,
        tt=1,
        tp=3,
        pos=anim_vec2([
            (0, (16.0, 19.6), EASE_LINEAR),
            (9, (16.0, 19.6), EASE_POP),
            (25, (16.0, 11.4), EASE_SPRING),
            (41, (16.0, 11.8), EASE_IN_OUT),
            (51, (16.0, 19.6), None),
        ]),
        opacity=anim_scalar([
            (0, 0, EASE_LINEAR),
            (8.5, 0, EASE_OUT),
            (10.5, 100, EASE_LINEAR),
            (48, 100, EASE_IN),
            (51, 0, None),
        ]),
        shapes=[
            gr([el((3.4, -2.0), (3.0, 3.0)), fl("#10B981", sid="color.accent")]),
            gr([rc((-2.0, -2.2), (5.6, 1.3), 0.65), fl("#94A3B8", opacity=75)]),
            gr([rc((-1.0, 0.2), (7.6, 1.3), 0.65), fl("#CBD5E1", opacity=85)]),
            gr([
                rc((0.0, 0.0), (14.4, 9.6), 1.8),
                st("#FDA4AF", width=1.1),
                fl("#FFF7ED", sid="color.surface"),
            ]),
        ],
    )

    # Open-back flap (visible ONLY while open: frames 8..50 behind the rising card!)
    flap_back = shape_layer(
        ind=5,
        pos=(16.0, 12.6),
        anchor=(0.0, -3.4),
        scale=anim_vec2([
            (0, (100, 0), EASE_LINEAR),
            (8, (100, 0), EASE_POP),
            (18, (100, -96), EASE_LINEAR),
            (42, (100, -96), EASE_IN),
            (50, (100, 0), None),
        ]),
        opacity=anim_scalar([
            (0, 0, EASE_LINEAR),
            (7.5, 0, EASE_LINEAR),
            (8.5, 100, EASE_LINEAR),
            (49.5, 100, EASE_LINEAR),
            (50.5, 0, None),
        ]),
        shapes=[
            gr([
                sh_static([(-9.8, -3.4), (9.8, -3.4), (0.0, 3.2)], closed=True),
                fl("#FB7185", sid="color.secondary"),
            ])
        ],
    )

    # Back envelope wall
    back = shape_layer(
        ind=6,
        shapes=[
            gr([rc((0.0, 3.0), (19.6, 13.0), 2.4), fl("#BE123C")]),
        ],
    )

    return make_comp(
        "mail",
        layers=[flap_front, pocket, card_matte, card, flap_back, back],
        slots={
            "color.primary": "#F43F5E",
            "color.secondary": "#FB7185",
            "color.accent": "#10B981",
            "color.surface": "#FFF7ED",
        },
    )


def icon_camera() -> dict[str, Any]:
    """Slate/blue camera body + cyan lens shutter blink + golden flash sparkle."""
    flash = shape_layer(
        ind=1,
        pos=(24.2, 8.2),
        scale=anim_vec2([
            (0, (0, 0), EASE_LINEAR),
            (12, (0, 0), EASE_POP),
            (20, (125, 125), EASE_OUT),
            (34, (0, 0), None),
        ]),
        rot=anim_scalar([(12, 0, EASE_OUT), (34, 90, None)]),
        shapes=[gr([sr((0.0, 0.0), 4, 3.8, 1.1), fl("#FBBF24", sid="color.accent")])],
    )

    root = null_layer(
        ind=10,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (106, 92), EASE_POP),
            (18, (96, 105), EASE_SPRING),
            (34, (100, 100), None),
        ]),
    )

    # Cyan lens + shutter blink
    lens = shape_layer(
        ind=2,
        parent=10,
        pos=(0.0, 1.4),
        shapes=[
            # Specular lens glint
            gr([el((-1.6, -1.6), (2.2, 2.2)), fl("#E0F2FE", sid="color.surface", opacity=80)]),
            # Shutter iris blinks shut!
            gr(
                [el((0.0, 0.0), (6.4, 6.4)), fl("#0E7490")],
                scale=anim_vec2([
                    (0, (100, 100), EASE_IN_OUT),
                    (12, (100, 12), EASE_POP),
                    (22, (100, 100), None),
                ]),
            ),
            gr([
                el((0.0, 0.0), (9.6, 9.6)),
                st("#E0F2FE", width=1.6, sid="color.surface"),
                fl("#06B6D4", sid="color.secondary"),
            ]),
        ],
    )

    # Camera body + viewfinder bump + shutter button
    body = shape_layer(
        ind=3,
        parent=10,
        pos=(0, 0),
        shapes=[
            # Top viewfinder bump
            gr([sh_static([(-4.6, -5.6), (-3.0, -8.8), (3.0, -8.8), (4.6, -5.6)], closed=True), fl("#2563EB")]),
            # Flash indicator dot
            gr([el((6.6, -2.4), (2.0, 2.0)), fl("#FBBF24", sid="color.accent")]),
            # Main camera body
            gr([
                rc((0.0, 1.4), (20.4, 14.2), 3.4),
                gloss_gf((-9, -5), (9, 8), top_alpha=0.32, bottom_alpha=0.20, bottom_hex="#1E3A8A"),
                fl("#3B82F6", sid="color.primary"),
            ]),
        ],
    )

    return make_comp(
        "camera",
        layers=[flash, lens, body, root],
        slots={
            "color.primary": "#3B82F6",
            "color.secondary": "#06B6D4",
            "color.accent": "#FBBF24",
            "color.surface": "#E0F2FE",
        },
    )


def icon_music() -> dict[str, Any]:
    """Magenta/violet beamed eighth notes bounce in alternating musical rhythm."""
    # Whole note group sways gently while left & right heads stagger-bounce!
    root = null_layer(
        ind=10,
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (10, -7, EASE_IN_OUT),
            (24, 8, EASE_IN_OUT),
            (38, -4, EASE_OUT),
            (56, 0, None),
        ]),
        pos=anim_vec2([
            (0, (16.0, 16.0), EASE_IN_OUT),
            (10, (16.0, 14.6), EASE_SPRING),
            (24, (16.0, 16.8), EASE_POP),
            (38, (16.0, 15.2), EASE_OUT),
            (56, (16.0, 16.0), None),
        ]),
    )

    # Top angled beam + stems
    beam = shape_layer(
        ind=1,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                sh_static([(-3.2, -5.8), (7.6, -8.8), (7.6, -5.6), (-3.2, -2.6)], closed=True),
                gf((-3, -8), (8, -5), [(0.0, "#EC4899"), (1.0, "#8B5CF6")], alpha_stops=[(0.0, 0.6), (1.0, 0.6)]),
                fl("#EC4899", sid="color.primary"),
            ]),
            # Left stem
            gr([sh_static([(-2.2, -4.4), (-2.2, 6.2)], closed=False), st("#EC4899", width=2.2, sid="color.primary")]),
            # Right stem
            gr([sh_static([(6.6, -7.2), (6.6, 3.8)], closed=False), st("#8B5CF6", width=2.2, sid="color.secondary")]),
        ],
    )

    left_head = shape_layer(
        ind=2,
        parent=10,
        pos=(-5.2, 6.6),
        rot=-18,
        scale=anim_vec2([
            (0, (100, 100), EASE_POP),
            (12, (124, 124), EASE_SPRING),
            (28, (96, 96), EASE_OUT),
            (46, (100, 100), None),
        ]),
        shapes=[
            gr([
                el((0.0, 0.0), (6.8, 5.2)),
                gloss_gf((-3, -2), (3, 2), top_alpha=0.35, bottom_alpha=0.18, bottom_hex="#9D174D"),
                fl("#EC4899", sid="color.primary"),
            ])
        ],
    )

    right_head = shape_layer(
        ind=3,
        parent=10,
        pos=(3.6, 4.2),
        rot=-18,
        scale=anim_vec2([
            (0, (100, 100), EASE_LINEAR),
            (8, (100, 100), EASE_POP),
            (22, (124, 124), EASE_SPRING),
            (38, (96, 96), EASE_OUT),
            (54, (100, 100), None),
        ]),
        shapes=[
            gr([
                el((0.0, 0.0), (6.8, 5.2)),
                gloss_gf((-3, -2), (3, 2), top_alpha=0.35, bottom_alpha=0.18, bottom_hex="#5B21B6"),
                fl("#8B5CF6", sid="color.secondary"),
            ])
        ],
    )

    # Floating accent sparkle top-left
    pulse = shape_layer(
        ind=4,
        pos=(7.8, 8.2),
        scale=anim_vec2([(0, (0, 0), EASE_LINEAR), (12, (0, 0), EASE_POP), (24, (105, 105), EASE_OUT), (40, (0, 0), None)]),
        shapes=[gr([sr((0.0, 0.0), 4, 2.4, 0.7), fl("#F472B6", sid="color.accent")])],
    )

    return make_comp(
        "music",
        layers=[left_head, right_head, beam, pulse, root],
        slots={
            "color.primary": "#EC4899",
            "color.secondary": "#8B5CF6",
            "color.accent": "#F472B6",
            "color.surface": "#FCE7F3",
        },
    )


def icon_palette() -> dict[str, Any]:
    """Warm cream artist palette with 4 colorful paint dots popping in sequence."""
    # Classic notched artist palette centered at (0, 0), spans ~[-10..10, -9.5..9.5]
    pal_v = [
        (0.0, -9.6),
        (9.6, -2.0),
        (7.4, 3.0),
        (3.4, 3.0),
        (3.6, 7.2),
        (-1.4, 9.6),
        (-9.8, 1.0),
    ]
    pal_i = [(-5.4, 0.0), (0.0, -4.6), (1.8, -1.2), (1.4, 0.4), (-1.2, -1.6), (2.8, 0.2), (-0.4, 5.6)]
    pal_o = [(5.4, 0.0), (0.0, 2.6), (-1.4, 1.2), (-1.6, 0.2), (0.6, 1.8), (-4.8, -0.2), (0.6, -5.6)]

    root = null_layer(
        ind=10,
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (12, -8, EASE_IN_OUT),
            (28, 7, EASE_SPRING),
            (46, 0, None),
        ]),
    )

    # 4 colorful paint dots popping in sequence!
    dots_spec = [
        (1, -5.0, -1.8, 0.0, "#EF4444", "color.secondary"),
        (2, -1.8, -5.4, 4.0, "#3B82F6", "color.accent"),
        (3, 3.2, -4.6, 8.0, "#10B981", "color.surface"),
        (4, -3.6, 3.8, 12.0, "#A855F7", None),
    ]
    dot_layers: list[dict[str, Any]] = []
    for ind, dx, dy, delay, color, sid in dots_spec:
        dot_layers.append(
            shape_layer(
                ind=ind,
                parent=10,
                pos=(dx, dy),
                scale=anim_vec2([
                    (0, (100, 100), EASE_IN_OUT),
                    (5 + delay, (55, 55), EASE_POP),
                    (17 + delay, (132, 132), EASE_SPRING),
                    (30 + delay, (100, 100), None),
                ]),
                shapes=[
                    gr([el((0.0, 0.0), (3.4, 3.4)), fl(color, sid=sid)]),
                ],
            )
        )

    body = shape_layer(
        ind=5,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                sh_static(pal_v, pal_i, pal_o, closed=True),
                st("#D97706", width=1.6),
                gloss_gf((-8, -8), (8, 8), top_alpha=0.35, bottom_alpha=0.14, bottom_hex="#B45309"),
                fl("#FDE68A", sid="color.primary"),
            ])
        ],
    )

    return make_comp(
        "palette",
        layers=[*dot_layers, body, root],
        slots={
            "color.primary": "#FDE68A",
            "color.secondary": "#EF4444",
            "color.accent": "#3B82F6",
            "color.surface": "#10B981",
        },
    )


def icon_terminal() -> dict[str, Any]:
    """Dark slate rounded terminal window + bright emerald `>_` prompt typing & cursor blink."""
    # Emerald `>` chevron + blinking `_` cursor
    prompt = shape_layer(
        ind=1,
        shapes=[
            # `>` chevron draws on via trim path
            gr([
                sh_static([(-6.0, -1.8), (-2.4, 1.4), (-6.0, 4.6)], closed=False),
                tm(
                    start=0.0,
                    end=anim_scalar([
                        (0, 100, EASE_IN),
                        (6, 0, EASE_SNAP),
                        (10, 0, EASE_OUT),
                        (22, 100, None),
                    ]),
                ),
                st("#10B981", width=2.2, sid="color.accent"),
            ]),
            # `_` cursor types in and blinks twice!
            gr([
                sh_static([(0.0, 4.6), (5.8, 4.6)], closed=False),
                tm(
                    start=0.0,
                    end=anim_scalar([
                        (0, 100, EASE_IN),
                        (8, 0, EASE_LINEAR),
                        (18, 0, EASE_OUT),
                        (28, 100, None),
                    ]),
                ),
                st(
                    "#34D399",
                    width=2.2,
                    sid="color.accent",
                    opacity=anim_scalar([
                        (0, 100, EASE_LINEAR),
                        (28, 100, EASE_LINEAR),
                        (33, 15, EASE_LINEAR),
                        (39, 100, EASE_LINEAR),
                        (45, 15, EASE_LINEAR),
                        (52, 100, None),
                    ]),
                ),
            ]),
        ],
    )

    # Terminal window with crisp bezel & 3 tiny macOS-inspired traffic dots
    window = shape_layer(
        ind=2,
        scale=anim_vec2([(0, (100, 100), EASE_POP), (16, (105, 105), EASE_SPRING), (34, (100, 100), None)]),
        shapes=[
            gr([el((-6.4, -5.8), (1.7, 1.7)), fl("#F43F5E")]),
            gr([el((-3.6, -5.8), (1.7, 1.7)), fl("#FBBF24")]),
            gr([el((-0.8, -5.8), (1.7, 1.7)), fl("#10B981")]),
            # Subtle divider bar
            gr([rc((0.0, -3.6), (19.6, 0.8), 0.0), fl("#475569", sid="color.surface", opacity=65)]),
            # Rounded dark slate body with visible border for Dark mode contrast!
            gr([
                rc((0.0, 0.4), (20.8, 17.6), 3.2),
                st("#64748B", width=1.6, sid="color.secondary"),
                gloss_gf((-9, -8), (9, 8), top_alpha=0.20, bottom_alpha=0.25, bottom_hex="#0F172A"),
                fl("#334155", sid="color.primary"),
            ]),
        ],
    )

    return make_comp(
        "terminal",
        layers=[prompt, window],
        slots={
            "color.primary": "#334155",
            "color.secondary": "#64748B",
            "color.accent": "#10B981",
            "color.surface": "#E2E8F0",
        },
    )


MEDIA_ICONS_B: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("mail", {"category": "productivity", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_mail()),
    ("camera", {"category": "productivity", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_camera()),
    ("music", {"category": "productivity", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_music()),
    ("palette", {"category": "productivity", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_palette()),
    ("terminal", {"category": "productivity", "mirror_rtl": True, "multicolor": True, "stateful": False, "has_slots": True}, icon_terminal()),
]
