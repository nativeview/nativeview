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


def icon_bookmark() -> dict[str, Any]:
    """Golden amber ribbon; rounded star pops upward with spring overshoot & spin, settles into richer orange-gold ribbon."""
    # Classic notched ribbon x: -7.5..7.5, y: -9.8..10.0
    ribbon_v = [
        (-5.5, -9.8),
        (5.5, -9.8),
        (7.5, -7.8),
        (7.5, 9.6),
        (0.0, 5.2),
        (-7.5, 9.6),
        (-7.5, -7.8),
    ]
    ribbon_i = [(0, 0), (0, 0), (0, -1.2), (0, 0), (0, 0), (0, 0), (0, 1.2)]
    ribbon_o = [(0, 0), (1.2, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, -1.2)]
    # Make top corners truly smooth rounded
    ribbon_v = [
        (-5.3, -9.8),
        (5.3, -9.8),
        (7.5, -7.6),
        (7.5, 9.4),
        (0.0, 5.0),
        (-7.5, 9.4),
        (-7.5, -7.6),
    ]
    ribbon_i = [(-1.2, 0), (0, 0), (0, -1.2), (0, 0), (0, 0), (0, 0), (0, 0)]
    ribbon_o = [(0, 0), (1.2, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, -1.2)]

    root = null_layer(
        ind=10,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (110, 88), EASE_POP),
            (22, (96, 106), EASE_SPRING),
            (36, (100, 100), EASE_LINEAR),
            (44, (100, 100), EASE_OUT),
            (60, (100, 100), None),
        ]),
    )

    # Rounded 5-point star popping upward & spinning!
    star_layer = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 14.5), EASE_IN_OUT),
            (7, (16.0, 15.6), EASE_POP),
            (18, (16.0, 9.4), EASE_SPRING),
            (32, (16.0, 14.5), EASE_LINEAR),
            (60, (16.0, 14.5), None),
        ]),
        scale=anim_vec2([
            (0, (92, 92), EASE_IN_OUT),
            (7, (82, 82), EASE_POP),
            (18, (124, 124), EASE_SPRING),
            (32, (102, 102), EASE_LINEAR),
            (46, (102, 102), EASE_OUT),
            (60, (92, 92), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (7, -14, EASE_POP),
            (28, 72, EASE_OUT),
            (42, 72, EASE_IN_OUT),
            (60, 0, None),
        ]),
        shapes=[
            gr([
                sr((0.0, 0.0), 5, 4.4, 2.2, outer_round=32, inner_round=18),
                fl("#FEF08A", sid="color.accent"),
            ])
        ],
    )

    # Sparkle dots when star peaks
    dots = shape_layer(
        ind=2,
        shapes=[
            *burst_rays_group(
                [(-135, 8.8, 11.5), (-90, 9.5, 12.0), (-45, 8.8, 11.5)],
                color="#FDE047",
                sid="color.accent",
                t_start=12,
                t_peak=22,
                t_end=33,
                width=1.5,
            )
        ],
    )

    glint = shape_layer(
        ind=3,
        parent=10,
        pos=(0, 0),
        shapes=[specular_pill((-4.4, -6.2), (1.6, 4.6), rot=0, opacity=45)],
    )

    # Alpha-matted rising rich orange-gold wipe on active!
    matte = shape_layer(
        ind=4,
        parent=10,
        pos=(0, 0),
        td=1,
        nm="ribbon_matte",
        shapes=[gr([sh_static(ribbon_v, ribbon_i, ribbon_o, closed=True), fl("#FFFFFF")])],
    )
    active_fill = shape_layer(
        ind=5,
        parent=10,
        pos=(0, 0),
        tt=1,
        tp=4,
        shapes=[
            gr(
                [
                    rc((0.0, 0.0), (18.0, 22.0), 0.0),
                    gloss_gf((-7, -9), (7, 9), top_alpha=0.30, bottom_alpha=0.18, bottom_hex="#9A3412"),
                    fl("#EA580C", sid="color.secondary"),
                ],
                pos=anim_vec2([
                    (0, (0.0, 22.0), EASE_LINEAR),
                    (10, (0.0, 22.0), EASE_OUT),
                    (26, (0.0, 0.0), EASE_LINEAR),
                    (40, (0.0, 0.0), EASE_IN_OUT),
                    (56, (0.0, 22.0), None),
                ]),
            )
        ],
    )

    ribbon_base = shape_layer(
        ind=6,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                sh_static(ribbon_v, ribbon_i, ribbon_o, closed=True),
                gloss_gf((-7, -9), (7, 9), top_alpha=0.35, bottom_alpha=0.16, bottom_hex="#B45309"),
                fl("#F59E0B", sid="color.primary"),
            ])
        ],
    )

    return make_comp(
        "bookmark",
        layers=[star_layer, dots, glint, matte, active_fill, ribbon_base, root],
        slots={
            "color.primary": "#F59E0B",
            "color.secondary": "#EA580C",
            "color.accent": "#FEF08A",
            "color.surface": "#FEF3C7",
        },
        stateful=True,
        active_frame=36,
    )


def icon_send() -> dict[str, Any]:
    """Azure paper plane banks & launches forward along curved dashed flight trail."""
    # Paper plane centered cleanly around (0, 0), tip at (9.4, -7.2)
    upper_wing = sh_static([(-9.2, -1.6), (9.4, -7.2), (-1.4, 1.8)], closed=True)
    lower_wing = sh_static([(-1.4, 1.8), (9.4, -7.2), (2.4, 8.2)], closed=True)
    inner_fold = sh_static([(-1.4, 1.8), (1.8, 3.8), (-1.0, 6.4)], closed=True)

    plane = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.2, 16.0), EASE_IN_OUT),
            (10, (13.4, 18.2), EASE_POP),
            (28, (19.0, 12.8), EASE_SPRING),
            (44, (16.4, 15.8), EASE_OUT),
            (60, (16.2, 16.0), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (10, 10, EASE_POP),
            (28, -8, EASE_SPRING),
            (46, 2, EASE_OUT),
            (60, 0, None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (10, (92, 92), EASE_POP),
            (26, (106, 106), EASE_OUT),
            (46, (100, 100), None),
        ]),
        shapes=[
            gr([
                upper_wing,
                gloss_gf((-8, -7), (8, 4), top_alpha=0.36, bottom_alpha=0.10, bottom_hex="#0369A1"),
                fl("#38BDF8", sid="color.primary"),
            ]),
            gr([
                lower_wing,
                gloss_gf((-2, -4), (6, 8), top_alpha=0.22, bottom_alpha=0.20, bottom_hex="#075985"),
                fl("#0284C7", sid="color.secondary"),
            ]),
            gr([inner_fold, fl("#0369A1", sid="color.surface")]),
        ],
    )

    # Curved dashed flight trail behind plane (live bounds inside 5..25)
    trail = shape_layer(
        ind=2,
        shapes=[
            gr([
                sh_static(
                    [(-10.5, 9.8), (-4.0, 6.2), (2.2, 1.0)],
                    [(0, 0), (-2.4, 2.2), (-2.2, 1.8)],
                    [(2.8, -0.6), (2.4, -2.0), (0, 0)],
                    closed=False,
                ),
                tm(
                    start=anim_scalar([
                        (0, 0, EASE_LINEAR),
                        (12, 0, EASE_OUT),
                        (30, 15, EASE_OUT),
                        (50, 100, None),
                    ]),
                    end=anim_scalar([
                        (0, 0, EASE_LINEAR),
                        (10, 0, EASE_OUT),
                        (26, 100, EASE_LINEAR),
                        (50, 100, None),
                    ]),
                ),
                st(
                    "#7DD3FC",
                    width=1.8,
                    sid="color.accent",
                    dashes=[
                        ("d", 2.0),
                        ("g", 2.5),
                        ("o", anim_scalar([(10, 0, EASE_LINEAR), (48, -14, None)])),
                    ],
                ),
            ])
        ],
    )

    return make_comp(
        "send",
        layers=[plane, trail],
        slots={
            "color.primary": "#38BDF8",
            "color.secondary": "#0284C7",
            "color.accent": "#7DD3FC",
            "color.surface": "#0369A1",
        },
    )


def icon_thumbs_up() -> dict[str, Any]:
    """Warm indigo/blue thumb tilts back in anticipation, pops up with golden burst lines."""
    # Hand body (right side) + cuff (left side) inside x: -10..10, y: -9.5..9.5
    hand_v = [
        (-4.0, -1.6),
        (-0.8, -9.0),
        (2.0, -8.8),
        (2.0, -2.4),
        (7.8, -2.4),
        (9.6, -0.4),
        (8.4, 7.6),
        (6.4, 9.2),
        (-4.0, 9.2),
    ]
    hand_i = [
        (0, 0),
        (-0.8, 1.6),
        (-1.2, -0.4),
        (0, -1.2),
        (0, 0),
        (0, -1.2),
        (0.6, -1.6),
        (1.2, 0),
        (0, 0),
    ]
    hand_o = [
        (0.8, -1.6),
        (1.0, -1.2),
        (1.2, 0.8),
        (0, 0),
        (1.4, 0),
        (0.2, 1.6),
        (-0.4, 1.2),
        (0, 0),
        (0, 0),
    ]

    hand_root = null_layer(
        ind=10,
        pos=anim_vec2([
            (0, (16.0, 16.5), EASE_IN_OUT),
            (9, (15.5, 17.6), EASE_POP),
            (22, (16.4, 14.6), EASE_SPRING),
            (38, (16.0, 16.5), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (9, 14, EASE_POP),
            (22, -14, EASE_SPRING),
            (38, 3, EASE_OUT),
            (56, 0, None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (9, (106, 92), EASE_POP),
            (22, (112, 112), EASE_SPRING),
            (38, (100, 100), None),
        ]),
    )

    hand = shape_layer(
        ind=2,
        parent=10,
        pos=(0, 0),
        shapes=[
            specular_pill((0.2, -5.8), (1.3, 3.0), rot=12, opacity=45),
            gr([
                sh_static(hand_v, hand_i, hand_o, closed=True),
                gloss_gf((-3, -8), (8, 9), top_alpha=0.34, bottom_alpha=0.18, bottom_hex="#1E1B4B"),
                fl("#6366F1", sid="color.primary"),
            ]),
            # Rounded cuff on left
            gr([
                rc((-7.6, 3.8), (4.6, 10.8), 1.8),
                gloss_gf((-9, -1), (-5, 9), top_alpha=0.28, bottom_alpha=0.18, bottom_hex="#1E3A8A"),
                fl("#3B82F6", sid="color.secondary"),
            ]),
            gr([el((-7.6, 6.6), (1.6, 1.6)), fl("#E0E7FF", sid="color.surface")]),
        ],
    )

    burst = shape_layer(
        ind=1,
        shapes=burst_rays_group(
            [(-108, 9.2, 11.8), (-78, 9.6, 12.2), (-48, 9.4, 12.0)],
            color="#FBBF24",
            sid="color.accent",
            t_start=14,
            t_peak=24,
            t_end=36,
            width=1.6,
        ),
    )

    return make_comp(
        "thumbs-up",
        layers=[burst, hand, hand_root],
        slots={
            "color.primary": "#6366F1",
            "color.secondary": "#3B82F6",
            "color.accent": "#FBBF24",
            "color.surface": "#E0E7FF",
        },
    )


SOCIAL_ICONS_B: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("bookmark", {"category": "social", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_bookmark()),
    ("send", {"category": "social", "mirror_rtl": True, "multicolor": True, "stateful": False, "has_slots": True}, icon_send()),
    ("thumbs-up", {"category": "social", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_thumbs_up()),
]
