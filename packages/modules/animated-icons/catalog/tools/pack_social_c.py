"""Social & Micro-Interactions pack (10 multicolor icons, Telegram + @minwookshin_ craft)."""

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
    bezier_obj,
    burst_rays_group,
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


def icon_flame() -> dict[str, Any]:
    """Vivid orange-to-yellow gradient flame; inner golden core pulses and flickers with rising ember."""
    # Organic flame anchored at bottom (0, 10.0), spans x: -8.2..8.2, y: -10.0..10.0
    outer_v = [
        (0.5, -10.2),   # flame tip
        (7.8, 1.4),     # right belly
        (0.0, 9.8),     # rounded base
        (-7.8, 1.8),    # left belly
        (-3.2, -3.6),   # left tongue notch
    ]
    outer_i = [
        (-1.2, 2.2),
        (0.6, -4.8),
        (5.4, 0.0),
        (0.0, 4.6),
        (-2.2, 1.6),
    ]
    outer_o = [
        (3.8, 3.2),
        (-0.4, 5.0),
        (-5.4, 0.0),
        (0.0, -3.2),
        (1.6, -2.6),
    ]

    inner_v = [
        (0.2, -3.2),
        (4.2, 3.6),
        (0.0, 8.2),
        (-4.2, 3.6),
    ]
    inner_i = [(-0.8, 1.4), (0.0, -2.4), (2.8, 0.0), (0.0, 2.4)]
    inner_o = [(1.4, 2.0), (0.0, 2.6), (-2.8, 0.0), (0.0, -2.4)]

    # Root anchored at flame base (16, 25.8) so squash/stretch/sway pivots organically at base!
    flame_root = null_layer(
        ind=10,
        pos=(16.0, 25.8),
        anchor=(0.0, 9.8),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (10, (108, 92), EASE_POP),
            (22, (94, 110), EASE_IN_OUT),
            (36, (104, 96), EASE_SPRING),
            (48, (98, 104), EASE_OUT),
            (60, (100, 100), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (12, -5, EASE_IN_OUT),
            (26, 6, EASE_IN_OUT),
            (42, -3, EASE_OUT),
            (60, 0, None),
        ]),
    )

    ember = shape_layer(
        ind=1,
        shapes=[
            gr(
                [el((0.0, 0.0), (2.4, 2.4)), fl("#FDE047", sid="color.accent")],
                pos=anim_vec2([
                    (0, (2.0, -6.0), EASE_LINEAR),
                    (10, (2.2, -5.5), EASE_OUT),
                    (32, (4.8, -11.4), EASE_OUT),
                    (46, (5.5, -12.0), None),
                ]),
                scale=anim_vec2([
                    (0, (0, 0), EASE_LINEAR),
                    (10, (0, 0), EASE_POP),
                    (20, (110, 110), EASE_OUT),
                    (40, (0, 0), None),
                ]),
                opacity=anim_scalar([
                    (0, 0, EASE_LINEAR),
                    (10, 0, EASE_OUT),
                    (16, 100, EASE_OUT),
                    (42, 0, None),
                ]),
            )
        ],
    )

    # Inner pulsing golden core alpha-matted inside outer flame!
    matte = shape_layer(
        ind=2,
        parent=10,
        pos=(0, 0),
        td=1,
        nm="flame_matte",
        shapes=[gr([sh_static(outer_v, outer_i, outer_o, closed=True), fl("#FFFFFF")])],
    )
    inner_core = shape_layer(
        ind=3,
        parent=10,
        pos=(0, 0),
        tt=1,
        tp=2,
        shapes=[
            gr(
                [
                    sh_static(inner_v, inner_i, inner_o, closed=True),
                    gf((0, -3), (0, 8), [(0.0, "#FEF9C3"), (1.0, "#FBBF24")], opacity=70),
                    fl("#FDE047", sid="color.accent"),
                ],
                anchor=(0.0, 8.2),
                pos=(0.0, 8.2),
                scale=anim_vec2([
                    (0, (100, 100), EASE_IN_OUT),
                    (14, (112, 118), EASE_IN_OUT),
                    (28, (92, 90), EASE_POP),
                    (42, (114, 116), EASE_OUT),
                    (60, (100, 100), None),
                ]),
            )
        ],
    )

    outer_flame = shape_layer(
        ind=4,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                sh_static(outer_v, outer_i, outer_o, closed=True),
                gf(
                    (0.0, -10.0),
                    (0.0, 9.8),
                    [(0.0, "#FDE047"), (0.45, "#F97316"), (1.0, "#EF4444")],
                    alpha_stops=[(0.0, 0.85), (0.5, 0.35), (1.0, 0.85)],
                ),
                fl("#F97316", sid="color.primary"),
            ])
        ],
    )

    return make_comp(
        "flame",
        layers=[ember, matte, inner_core, outer_flame, flame_root],
        slots={
            "color.primary": "#F97316",
            "color.secondary": "#EF4444",
            "color.accent": "#FDE047",
            "color.surface": "#FFF7ED",
        },
    )


def icon_sparkles() -> dict[str, Any]:
    """Golden-amber 4-point main star + 2 staggered lilac/gold companion stars twirling & popping."""
    main_star = shape_layer(
        ind=1,
        pos=(14.5, 16.5),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (82, 82), EASE_POP),
            (22, (118, 118), EASE_SPRING),
            (40, (100, 100), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_ANTICIPATE),
            (8, -12, EASE_POP),
            (32, 90, EASE_OUT),
            (60, 90, None),
        ]),
        shapes=[
            gr([el((0.0, 0.0), (2.8, 2.8)), fl("#FFFBEB", sid="color.surface", opacity=75)]),
            gr([
                sr((0.0, 0.0), 4, 8.6, 2.3, outer_round=6, inner_round=4),
                gloss_gf((-7, -7), (7, 7), top_alpha=0.40, bottom_alpha=0.16, bottom_hex="#B45309"),
                fl("#F59E0B", sid="color.primary"),
            ]),
        ],
    )

    lilac_star = shape_layer(
        ind=2,
        pos=(23.2, 9.2),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN),
            (10, (35, 35), EASE_POP),
            (26, (124, 124), EASE_SPRING),
            (44, (100, 100), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_LINEAR),
            (10, 0, EASE_POP),
            (36, -90, EASE_OUT),
            (60, -90, None),
        ]),
        shapes=[
            gr([
                sr((0.0, 0.0), 4, 4.4, 1.3, outer_round=6, inner_round=4),
                gloss_gf((-4, -4), (4, 4), top_alpha=0.35, bottom_alpha=0.15, bottom_hex="#6B21A8"),
                fl("#A855F7", sid="color.secondary"),
            ])
        ],
    )

    gold_star = shape_layer(
        ind=3,
        pos=(23.6, 22.8),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN),
            (16, (30, 30), EASE_POP),
            (32, (128, 128), EASE_SPRING),
            (50, (100, 100), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_LINEAR),
            (16, 0, EASE_POP),
            (42, 90, EASE_OUT),
            (60, 90, None),
        ]),
        shapes=[
            gr([
                sr((0.0, 0.0), 4, 3.4, 1.0, outer_round=6, inner_round=4),
                fl("#FBBF24", sid="color.accent"),
            ])
        ],
    )

    # Dashed orbit shimmer arc
    orbit = shape_layer(
        ind=4,
        pos=(14.5, 16.5),
        shapes=[
            gr([
                sh_arc(0.0, 0.0, 10.0, 10.0, 120, 240, segments=2),
                tm(
                    start=anim_scalar([(0, 0, EASE_LINEAR), (14, 0, EASE_OUT), (42, 100, None)]),
                    end=anim_scalar([(0, 0, EASE_LINEAR), (10, 0, EASE_OUT), (28, 100, None)]),
                ),
                st(
                    "#FDE047",
                    width=1.4,
                    sid="color.accent",
                    dashes=[("d", 1.8), ("g", 2.4)],
                ),
            ])
        ],
    )

    return make_comp(
        "sparkles",
        layers=[main_star, lilac_star, gold_star, orbit],
        slots={
            "color.primary": "#F59E0B",
            "color.secondary": "#A855F7",
            "color.accent": "#FBBF24",
            "color.surface": "#FFFBEB",
        },
    )


def icon_share() -> dict[str, Any]:
    """Bright teal curved share arrow launching out of rounded box with bounce."""
    # Curved arrow launching up-right from (-1.5, 2.5) to (9.0, -6.2)
    arrow_layer = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 16.0), EASE_IN_OUT),
            (9, (14.4, 17.6), EASE_POP),
            (24, (18.4, 13.6), EASE_SPRING),
            (42, (16.0, 16.0), None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (9, (92, 92), EASE_POP),
            (24, (108, 108), EASE_OUT),
            (42, (100, 100), None),
        ]),
        shapes=[
            # Curved shaft
            gr([
                sh_static(
                    [(-1.2, 3.0), (1.6, -2.6), (8.4, -5.2)],
                    [(0, 0), (-1.4, 1.8), (-2.6, 0.2)],
                    [(0.4, -2.8), (1.8, -1.6), (0, 0)],
                    closed=False,
                ),
                st("#14B8A6", width=2.5, sid="color.primary"),
            ]),
            # Arrowhead at (8.6, -5.2)
            gr([
                sh_static([(4.6, -8.4), (9.0, -5.2), (5.2, -1.6)], closed=False),
                st("#14B8A6", width=2.5, sid="color.primary"),
            ]),
        ],
    )

    # Dashed motion trail inside curve
    trail = shape_layer(
        ind=2,
        shapes=[
            gr([
                sh_static(
                    [(-2.2, 4.4), (1.0, -1.2), (6.4, -4.4)],
                    [(0, 0), (-1.2, 1.4), (-1.8, 0.6)],
                    [(0.6, -2.2), (1.4, -1.2), (0, 0)],
                    closed=False,
                ),
                tm(
                    start=anim_scalar([(0, 0, EASE_LINEAR), (14, 0, EASE_OUT), (38, 100, None)]),
                    end=anim_scalar([(0, 0, EASE_LINEAR), (10, 0, EASE_OUT), (26, 100, None)]),
                ),
                st("#5EEAD4", width=1.6, sid="color.accent", dashes=[("d", 1.8), ("g", 2.2)]),
            ])
        ],
    )

    # Open rounded container box on bottom-left
    box = shape_layer(
        ind=3,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (9, (107, 93), EASE_POP),
            (22, (96, 104), EASE_OUT),
            (38, (100, 100), None),
        ]),
        shapes=[
            # Subtle glassy tinted surface fill (clean on both Light and Dark)
            gr([
                rc((-1.4, 2.2), (14.6, 14.0), 3.4),
                fl("#14B8A6", sid="color.surface", opacity=18),
            ]),
            # Crisp open-top-right rounded stroke
            gr([
                sh_static(
                    [(-1.2, -4.8), (-6.2, -4.8), (-8.8, -2.2), (-8.8, 6.4), (-6.2, 9.0), (3.4, 9.0), (6.0, 6.4), (6.0, 2.6)],
                    [(0, 0), (0, 0), (0, -1.4), (0, 0), (-1.4, 0), (0, 0), (0, 1.4), (0, 0)],
                    [(0, 0), (-1.4, 0), (0, 0), (0, 1.4), (0, 0), (1.4, 0), (0, 0), (0, 0)],
                    closed=False,
                ),
                st("#0D9488", width=2.4, sid="color.secondary"),
            ]),
        ],
    )

    return make_comp(
        "share",
        layers=[arrow_layer, trail, box],
        slots={
            "color.primary": "#14B8A6",
            "color.secondary": "#0D9488",
            "color.accent": "#5EEAD4",
            "color.surface": "#CCFBF1",
        },
    )


SOCIAL_ICONS_C: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("flame", {"category": "social", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_flame()),
    ("sparkles", {"category": "social", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_sparkles()),
    ("share", {"category": "social", "mirror_rtl": True, "multicolor": True, "stateful": False, "has_slots": True}, icon_share()),
]
