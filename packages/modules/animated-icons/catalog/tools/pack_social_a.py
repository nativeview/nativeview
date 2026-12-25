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


def _heart_bezier(scale: float = 1.0) -> dict[str, Any]:
    """Plump, symmetrical Apple/Telegram heart centered at (0, 0), live bounds ~[-9.6..9.6, -8.4..9.4]."""
    s = scale
    verts = [
        (0.0 * s, -4.6 * s),   # top cleft
        (5.4 * s, -8.4 * s),   # right lobe crest
        (9.6 * s, -2.6 * s),   # right outer cheek
        (0.0 * s, 9.2 * s),    # bottom tip
        (-9.6 * s, -2.6 * s),  # left outer cheek
        (-5.4 * s, -8.4 * s),  # left lobe crest
    ]
    ins = [
        (-1.6 * s, -3.2 * s),
        (-3.2 * s, 0.0 * s),
        (0.0 * s, -3.6 * s),
        (4.6 * s, -2.6 * s),
        (0.0 * s, 4.4 * s),
        (-3.0 * s, 0.0 * s),
    ]
    outs = [
        (1.6 * s, -3.2 * s),
        (3.0 * s, 0.0 * s),
        (0.0 * s, 4.4 * s),
        (-4.6 * s, -2.6 * s),
        (0.0 * s, -3.6 * s),
        (3.2 * s, 0.0 * s),
    ]
    return bezier_obj(verts, ins, outs, closed=True)


def icon_chat_bubble() -> dict[str, Any]:
    """Sky-blue rounded speech bubble; expressive dark eyes blink & wink with cute smile pop."""
    # Speech bubble with bottom-left tail, centered at (0, 0), spans ~[-10..10, -8.8..9.6]
    bubble_v = [
        (0.0, -8.6),
        (10.0, -0.8),
        (0.0, 7.0),
        (-4.0, 6.8),
        (-8.6, 9.4),
        (-7.6, 4.6),
        (-10.0, -0.8),
    ]
    bubble_i = [
        (-5.6, 0.0),
        (0.0, -4.6),
        (5.6, 0.0),
        (1.2, 0.1),
        (1.6, -0.2),
        (-0.8, 1.4),
        (0.0, 2.8),
    ]
    bubble_o = [
        (5.6, 0.0),
        (0.0, 4.4),
        (-1.6, 0.0),
        (-1.2, 1.2),
        (-0.8, -0.6),
        (-1.6, -1.6),
        (0.0, -4.6),
    ]

    root = null_layer(
        ind=10,
        pos=anim_vec2([
            (0, (16.0, 16.0), EASE_IN_OUT),
            (8, (16.0, 16.9), EASE_POP),
            (22, (16.0, 14.7), EASE_SPRING),
            (38, (16.0, 16.2), EASE_OUT),
            (60, (16.0, 16.0), None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (108, 91), EASE_POP),
            (20, (95, 107), EASE_SPRING),
            (34, (102, 98), EASE_OUT),
            (60, (100, 100), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (8, -5, EASE_POP),
            (22, 6, EASE_SPRING),
            (40, -2, EASE_OUT),
            (60, 0, None),
        ]),
    )

    # Expressive face layer (eyes + smile) parented to root
    left_eye = gr(
        [
            el((0.0, 0.0), (2.4, 2.8)),
            fl("#0F172A", sid="color.accent"),
        ],
        pos=(-3.2, -1.6),
        scale=anim_vec2([
            (0, (100, 100), EASE_LINEAR),
            (10, (100, 100), EASE_IN_OUT),
            (14, (110, 16), EASE_OUT),
            (19, (100, 105), EASE_OUT),
            (24, (100, 100), None),
        ]),
    )
    right_eye = gr(
        [
            el((0.0, 0.0), (2.4, 2.8)),
            fl("#0F172A", sid="color.accent"),
        ],
        pos=(3.2, -1.6),
        scale=anim_vec2([
            (0, (100, 100), EASE_LINEAR),
            (10, (100, 100), EASE_IN_OUT),
            (14, (112, 16), EASE_OUT),
            (19, (100, 100), EASE_IN_OUT),
            (24, (115, 15), EASE_LINEAR),
            (34, (115, 15), EASE_POP),
            (42, (100, 100), None),
        ]),
    )
    # Cute rosy cheek blushes appear during smile pop!
    cheeks = gr(
        [
            el((-5.5, 0.8), (2.4, 1.4)),
            el((5.5, 0.8), (2.4, 1.4)),
            fl("#FB7185", opacity=anim_scalar([
                (0, 35, EASE_OUT),
                (20, 80, EASE_LINEAR),
                (38, 80, EASE_OUT),
                (56, 35, None),
            ])),
        ]
    )
    smile = gr(
        [
            sh_arc(0.0, 0.6, 3.0, 2.3, 22, 158, segments=2),
            st("#0F172A", width=1.65, sid="color.accent"),
        ],
        pos=anim_vec2([
            (0, (0.0, 0.2), EASE_POP),
            (22, (0.0, -0.3), EASE_SPRING),
            (44, (0.0, 0.2), None),
        ]),
        scale=anim_vec2([
            (0, (92, 92), EASE_POP),
            (24, (118, 118), EASE_SPRING),
            (44, (92, 92), None),
        ]),
    )
    face_layer = shape_layer(ind=1, parent=10, pos=(0, 0), shapes=[left_eye, right_eye, smile, cheeks])

    bubble_layer = shape_layer(
        ind=2,
        parent=10,
        pos=(0, 0),
        shapes=[
            specular_pill((-4.2, -5.2), (4.6, 1.6), rot=-16, opacity=45),
            gr([
                sh_static(bubble_v, bubble_i, bubble_o, closed=True),
                gloss_gf((-8, -8), (8, 8), top_alpha=0.36, bottom_alpha=0.18, bottom_hex="#0369A1"),
                fl("#38BDF8", sid="color.primary"),
            ]),
        ],
    )
    return make_comp(
        "chat-bubble",
        layers=[face_layer, bubble_layer, root],
        slots={
            "color.primary": "#38BDF8",
            "color.secondary": "#0284C7",
            "color.accent": "#0F172A",
            "color.surface": "#E0F2FE",
        },
    )


def icon_repost() -> dict[str, Any]:
    """Emerald circular arrows spin 180° while deep-green checkmark draws on in center."""
    # Top arc + arrowhead, bottom arc + arrowhead around radius 8.8
    spin_layer = shape_layer(
        ind=2,
        rot=anim_scalar([
            (0, 0, EASE_ANTICIPATE),
            (10, -14, EASE_POP),
            (36, 180, EASE_OUT),
            (60, 180, None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (10, (93, 93), EASE_POP),
            (24, (107, 107), EASE_OUT),
            (44, (100, 100), None),
        ]),
        shapes=[
            # Top curved arrow (from 205 deg to 345 deg -> clockwise up and right)
            gr([
                sh_arc(0.0, 0.0, 8.6, 8.6, 200, 342, segments=2),
                st("#10B981", width=2.5, sid="color.primary"),
            ]),
            # Top-right arrowhead at ~342 deg: (8.18, -2.66)
            gr([
                sh_static([(5.4, -5.6), (8.6, -2.2), (10.6, -5.8)], closed=False),
                st("#10B981", width=2.4, sid="color.primary"),
            ]),
            # Bottom curved arrow (from 20 deg to 162 deg)
            gr([
                sh_arc(0.0, 0.0, 8.6, 8.6, 20, 162, segments=2),
                st("#059669", width=2.5, sid="color.secondary"),
            ]),
            # Bottom-left arrowhead at ~162 deg: (-8.18, 2.66)
            gr([
                sh_static([(-5.4, 5.6), (-8.6, 2.2), (-10.6, 5.8)], closed=False),
                st("#059669", width=2.4, sid="color.secondary"),
            ]),
        ],
    )

    # Center badge + trim-path checkmark
    check_layer = shape_layer(
        ind=1,
        shapes=[
            gr([
                sh_static([(-3.2, 0.2), (-0.8, 2.7), (3.5, -2.5)], closed=False),
                tm(
                    start=0.0,
                    end=anim_scalar([
                        (0, 0, EASE_LINEAR),
                        (18, 0, EASE_POP),
                        (34, 100, EASE_LINEAR),
                        (48, 100, EASE_IN),
                        (58, 0, None),
                    ]),
                ),
                st("#065F46", width=2.3, sid="color.accent"),
            ]),
            gr(
                [
                    el((0.0, 0.0), (11.2, 11.2)),
                    fl("#D1FAE5", sid="color.surface"),
                ],
                scale=anim_vec2([
                    (0, (0, 0), EASE_LINEAR),
                    (14, (0, 0), EASE_POP),
                    (28, (100, 100), EASE_LINEAR),
                    (46, (100, 100), EASE_IN),
                    (58, (0, 0), None),
                ]),
            ),
        ],
    )
    return make_comp(
        "repost",
        layers=[check_layer, spin_layer],
        slots={
            "color.primary": "#10B981",
            "color.secondary": "#059669",
            "color.accent": "#065F46",
            "color.surface": "#D1FAE5",
        },
    )


def icon_heart() -> dict[str, Any]:
    """Coral-red glossy heart squashes, turns rose-pink via alpha-matte wipe, pops ^ ^ eyes & gold sparkles."""
    root = null_layer(
        ind=10,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (7, (114, 84), EASE_POP),
            (19, (115, 115), EASE_SPRING),
            (32, (100, 100), EASE_LINEAR),
            (40, (100, 100), EASE_IN_OUT),
            (50, (94, 104), EASE_OUT),
            (60, (100, 100), None),
        ]),
        pos=anim_vec2([
            (0, (16.0, 16.3), EASE_IN_OUT),
            (7, (16.0, 17.4), EASE_POP),
            (19, (16.0, 14.9), EASE_SPRING),
            (32, (16.0, 16.3), EASE_LINEAR),
            (60, (16.0, 16.3), None),
        ]),
    )

    # Sparkle burst + mini floating heart (outside root so they stay inside 4..28)
    sparkles = shape_layer(
        ind=1,
        shapes=[
            *burst_rays_group(
                [(-145, 9.5, 12.2), (-90, 9.0, 11.8), (-35, 9.5, 12.2), (20, 9.6, 12.0), (160, 9.6, 12.0)],
                color="#FBBF24",
                sid="color.accent",
                t_start=11,
                t_peak=22,
                t_end=34,
                width=1.6,
            ),
            # Gold 4-point star top-right
            gr(
                [sr((0.0, 0.0), 4, 2.4, 0.75), fl("#FBBF24", sid="color.accent")],
                pos=anim_vec2([(0, (8.2, -7.2), EASE_LINEAR), (12, (8.0, -7.2), EASE_POP), (24, (10.8, -10.2), EASE_OUT), (38, (11.2, -10.6), None)]),
                scale=anim_vec2([(0, (0, 0), EASE_LINEAR), (12, (0, 0), EASE_POP), (22, (105, 105), EASE_OUT), (36, (0, 0), None)]),
                rot=anim_scalar([(12, 0, EASE_OUT), (36, 90, None)]),
            ),
            # Mini rose heart floating top-left
            gr(
                [{"ty": "sh", "ks": {"a": 0, "k": _heart_bezier(0.22)}}, fl("#FB7185", sid="color.secondary")],
                pos=anim_vec2([(0, (-7.8, -6.8), EASE_LINEAR), (13, (-8.0, -6.8), EASE_POP), (26, (-10.6, -10.2), EASE_OUT), (40, (-11.0, -10.8), None)]),
                scale=anim_vec2([(0, (0, 0), EASE_LINEAR), (13, (0, 0), EASE_POP), (23, (105, 105), EASE_OUT), (38, (0, 0), None)]),
                rot=-18,
            ),
        ],
    )

    # Happy ^ ^ eyes popping inside heart during active!
    eyes_layer = shape_layer(
        ind=2,
        parent=10,
        pos=(0, 0),
        opacity=anim_scalar([
            (0, 0, EASE_LINEAR),
            (13, 0, EASE_OUT),
            (19, 100, EASE_LINEAR),
            (38, 100, EASE_IN),
            (47, 0, None),
        ]),
        scale=anim_vec2([
            (0, (40, 40), EASE_LINEAR),
            (13, (40, 40), EASE_POP),
            (23, (105, 105), EASE_OUT),
            (38, (100, 100), EASE_IN),
            (47, (40, 40), None),
        ]),
        shapes=[
            gr([
                sh_arc(-3.2, 0.2, 2.0, 1.7, 200, 340, segments=2),
                sh_arc(3.2, 0.2, 2.0, 1.7, 200, 340, segments=2),
                st("#FFF1F2", width=1.65, sid="color.surface"),
            ]),
        ],
    )

    # Specular white glint on upper-left lobe
    glint_layer = shape_layer(
        ind=3,
        parent=10,
        pos=(0, 0),
        shapes=[
            specular_pill((-4.8, -4.4), (3.8, 1.6), rot=-38, opacity=50),
        ],
    )

    # Alpha-matted rising rose-pink fill wipe inside the heart!
    heart_matte = shape_layer(
        ind=4,
        parent=10,
        pos=(0, 0),
        td=1,
        nm="heart_matte",
        shapes=[gr([{"ty": "sh", "ks": {"a": 0, "k": _heart_bezier(1.0)}}, fl("#FFFFFF")])],
    )
    rose_wipe = shape_layer(
        ind=5,
        parent=10,
        pos=(0, 0),
        tt=1,
        tp=4,
        shapes=[
            gr(
                [
                    rc((0.0, 0.0), (24.0, 22.0), 0.0),
                    gloss_gf((-8, -8), (8, 8), top_alpha=0.34, bottom_alpha=0.14, bottom_hex="#9F1239"),
                    fl("#FB7185", sid="color.secondary"),
                ],
                pos=anim_vec2([
                    (0, (0.0, 22.0), EASE_LINEAR),
                    (9, (0.0, 22.0), EASE_OUT),
                    (22, (0.0, 0.0), EASE_LINEAR),
                    (40, (0.0, 0.0), EASE_IN_OUT),
                    (54, (0.0, 22.0), None),
                ]),
            )
        ],
    )

    # Base coral-red glossy heart
    heart_base = shape_layer(
        ind=6,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                {"ty": "sh", "ks": {"a": 0, "k": _heart_bezier(1.0)}},
                gloss_gf((-8, -8), (8, 9), top_alpha=0.35, bottom_alpha=0.22, bottom_hex="#881337"),
                fl("#F43F5E", sid="color.primary"),
            ])
        ],
    )

    return make_comp(
        "heart",
        layers=[sparkles, eyes_layer, glint_layer, heart_matte, rose_wipe, heart_base, root],
        slots={
            "color.primary": "#F43F5E",
            "color.secondary": "#FB7185",
            "color.accent": "#FBBF24",
            "color.surface": "#FFF1F2",
        },
        stateful=True,
        active_frame=36,
    )


def icon_analytics() -> dict[str, Any]:
    """Violet 3-bar chart; bars stagger-rise while vibrant upward trend arrow draws on above."""
    def bar_layer(ind: int, x: float, h: float, delay: float, color: str, sid: str) -> dict[str, Any]:
        # Anchor at bottom (0, 0), rect extends upward from 0 to -h -> center at (0, -h/2)
        return shape_layer(
            ind=ind,
            pos=(16.0 + x, 25.5),
            scale=anim_vec2([
                (0, (100, 100), EASE_IN_OUT),
                (5 + delay, (108, 45), EASE_POP),
                (19 + delay, (96, 112), EASE_SPRING),
                (34 + delay, (100, 100), None),
            ]),
            shapes=[
                gr([
                    rc((0.0, -h * 0.5), (4.4, h), 1.6),
                    gloss_gf((-2.2, -h), (2.2, 0), top_alpha=0.32, bottom_alpha=0.18, bottom_hex="#312E81"),
                    fl(color, sid=sid),
                ])
            ],
        )

    # Trend arrow path drawing across top
    arrow_layer = shape_layer(
        ind=1,
        shapes=[
            gr([
                sh_static([(-9.2, -1.5), (-2.5, -5.2), (1.8, -3.0), (8.6, -9.2)], closed=False),
                tm(
                    start=0.0,
                    end=anim_scalar([
                        (0, 100, EASE_IN),
                        (8, 0, EASE_SNAP),
                        (12, 0, EASE_OUT),
                        (30, 100, None),
                    ]),
                ),
                st("#F59E0B", width=2.2, sid="color.accent"),
            ]),
            gr(
                [
                    sh_static([(4.8, -9.4), (8.8, -9.4), (8.8, -5.4)], closed=False),
                    st("#F59E0B", width=2.2, sid="color.accent"),
                ],
                scale=anim_vec2([
                    (0, (100, 100), EASE_IN),
                    (7, (0, 0), EASE_LINEAR),
                    (24, (0, 0), EASE_POP),
                    (34, (100, 100), None),
                ]),
            ),
        ],
    )

    baseline = shape_layer(
        ind=5,
        shapes=[
            gr([
                rc((0.0, 10.2), (21.0, 1.8), 0.9),
                fl("#DDD6FE", sid="color.surface"),
            ])
        ],
    )

    b1 = bar_layer(4, -6.5, 7.5, 0.0, "#A78BFA", "color.secondary")
    b2 = bar_layer(3, 0.0, 11.5, 4.0, "#8B5CF6", "color.primary")
    b3 = bar_layer(2, 6.5, 15.0, 8.0, "#7C3AED", "color.primary")

    return make_comp(
        "analytics",
        layers=[arrow_layer, b3, b2, b1, baseline],
        slots={
            "color.primary": "#8B5CF6",
            "color.secondary": "#A78BFA",
            "color.accent": "#F59E0B",
            "color.surface": "#DDD6FE",
        },
    )


SOCIAL_ICONS_A: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("chat-bubble", {"category": "social", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_chat_bubble()),
    ("repost", {"category": "social", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_repost()),
    ("heart", {"category": "social", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_heart()),
    ("analytics", {"category": "social", "mirror_rtl": True, "multicolor": True, "stateful": False, "has_slots": True}, icon_analytics()),
]
