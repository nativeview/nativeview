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

def icon_profile() -> dict[str, Any]:
    """Indigo head + shoulders pop with subtle sky halo ring pulse."""
    head = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 11.4), EASE_IN_OUT),
            (7, (16.0, 12.2), EASE_POP),
            (19, (16.0, 10.2), EASE_SPRING),
            (36, (16.0, 11.2), EASE_OUT),
            (60, (16.0, 11.4), None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_POP),
            (19, (114, 114), EASE_SPRING),
            (36, (104, 104), EASE_OUT),
            (60, (100, 100), None),
        ]),
        shapes=[
            specular_pill((-1.2, -1.4), (2.2, 1.2), rot=-35, opacity=45),
            gr([
                el((0.0, 0.0), (8.2, 8.2)),
                st("#6366F1", width=2.0, sid="color.primary", opacity=active_stroke_opacity()),
                gloss_gf((-4, -4), (4, 4), top_alpha=0.35, bottom_alpha=0.16, bottom_hex="#3730A3"),
                fl("#818CF8", sid="color.secondary", opacity=active_fill_opacity()),
            ]),
        ],
    )

    # Rounded shoulders arch (y: 1.4..9.4, x: -8.8..8.8)
    shoulders_v = [(-8.6, 8.8), (-8.6, 4.8), (0.0, 1.2), (8.6, 4.8), (8.6, 8.8)]
    shoulders_i = [(0, 0), (0, 2.2), (-4.6, 0.0), (0, -2.4), (0, 0)]
    shoulders_o = [(0, 0), (0, -2.4), (4.6, 0.0), (0, 2.2), (0, 0)]

    shoulders = shape_layer(
        ind=2,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (108, 92), EASE_POP),
            (22, (102, 106), EASE_SPRING),
            (36, (100, 100), None),
        ]),
        shapes=[
            gr([
                sh_static(shoulders_v, shoulders_i, shoulders_o, closed=True),
                st("#6366F1", width=2.0, sid="color.primary", opacity=active_stroke_opacity()),
                gloss_gf((-7, 1), (7, 9), top_alpha=0.30, bottom_alpha=0.18, bottom_hex="#312E81"),
                fl("#6366F1", sid="color.primary", opacity=active_fill_opacity()),
            ])
        ],
    )

    # Subtle sky halo ring pulse around head/avatar
    halo = shape_layer(
        ind=3,
        scale=anim_vec2([
            (0, (82, 82), EASE_LINEAR),
            (8, (82, 82), EASE_OUT),
            (28, (112, 112), EASE_OUT),
            (46, (116, 116), None),
        ]),
        opacity=anim_scalar([
            (0, 0, EASE_LINEAR),
            (8, 0, EASE_OUT),
            (16, 70, EASE_OUT),
            (38, 0, None),
        ]),
        shapes=[
            gr([el((0.0, 0.0), (20.0, 20.0)), st("#38BDF8", width=1.6, sid="color.accent")]),
        ],
    )

    return make_comp(
        "profile",
        layers=[head, shoulders, halo],
        slots={
            "color.primary": "#6366F1",
            "color.secondary": "#818CF8",
            "color.accent": "#38BDF8",
            "color.surface": "#EEF2FF",
        },
        stateful=True,
        active_frame=36,
    )


def icon_settings() -> dict[str, Any]:
    """Slate/blue 6-tooth gear smoothly rotates 60° with inner cyan hub pulse."""
    # Build crisp 6-tooth mechanical gear polygon (24 vertices) centered at (0, 0), r_out=10.2, r_in=7.4
    gear_v: list[tuple[float, float]] = []
    teeth = 6
    for i in range(teeth):
        base = math.radians(i * (360.0 / teeth) - 90.0)
        for da, r in ((-14.0, 7.4), (-9.0, 10.2), (9.0, 10.2), (14.0, 7.4)):
            a = base + math.radians(da)
            gear_v.append((math.cos(a) * r, math.sin(a) * r))

    hub = shape_layer(
        ind=1,
        scale=anim_vec2([
            (0, (100, 100), EASE_POP),
            (20, (124, 124), EASE_SPRING),
            (36, (106, 106), EASE_IN_OUT),
            (60, (100, 100), None),
        ]),
        shapes=[
            gr([
                el((0.0, 0.0), (6.4, 6.4)),
                st("#38BDF8", width=2.0, sid="color.accent"),
                fl("#E2E8F0", sid="color.surface"),
            ])
        ],
    )

    gear = shape_layer(
        ind=2,
        rot=anim_scalar([
            (0, 0, EASE_ANTICIPATE),
            (8, -8, EASE_POP),
            (34, 60, EASE_LINEAR),
            (40, 60, EASE_IN_OUT),
            (60, 0, None),
        ]),
        shapes=[
            gr([
                sh_static(gear_v, closed=True),
                st("#475569", width=1.9, sid="color.primary", opacity=active_stroke_opacity()),
                gloss_gf((-8, -8), (8, 8), top_alpha=0.34, bottom_alpha=0.18, bottom_hex="#1E293B"),
                fl("#3B82F6", sid="color.secondary", opacity=active_fill_opacity()),
            ])
        ],
    )

    return make_comp(
        "settings",
        layers=[hub, gear],
        slots={
            "color.primary": "#475569",
            "color.secondary": "#3B82F6",
            "color.accent": "#38BDF8",
            "color.surface": "#E2E8F0",
        },
        stateful=True,
        active_frame=36,
    )


def icon_inbox() -> dict[str, Any]:
    """Sky tray catches a descending emerald/white letter with warm tray squash."""
    # Tray silhouette with center dip: x -9.5..9.5, y 0..9.5
    tray_v = [(-9.5, 0.2), (-4.0, 0.2), (-2.6, 3.0), (2.6, 3.0), (4.0, 0.2), (9.5, 0.2), (9.5, 7.6), (7.5, 9.6), (-7.5, 9.6), (-9.5, 7.6)]

    # Descending letter
    letter = shape_layer(
        ind=2,
        pos=anim_vec2([
            (0, (16.0, 12.2), EASE_IN_OUT),
            (8, (16.0, 8.8), EASE_POP),
            (22, (16.0, 15.2), EASE_SPRING),
            (36, (16.0, 14.4), EASE_IN_OUT),
            (58, (16.0, 12.2), None),
        ]),
        scale=anim_vec2([
            (0, (92, 92), EASE_POP),
            (20, (106, 94), EASE_SPRING),
            (36, (100, 100), EASE_OUT),
            (58, (92, 92), None),
        ]),
        shapes=[
            # Emerald V-flap on letter
            gr([
                sh_static([(-5.2, -3.2), (0.0, 0.4), (5.2, -3.2)], closed=False),
                st("#10B981", width=1.8, sid="color.secondary"),
            ]),
            gr([
                rc((0.0, 0.0), (12.8, 9.0), 1.8),
                st("#10B981", width=1.6, sid="color.secondary"),
                fl("#F8FAFC", sid="color.surface"),
            ]),
        ],
    )

    # Front sky tray catches letter with squash!
    tray = shape_layer(
        ind=1,
        pos=(16.0, 25.6),
        anchor=(0.0, 9.6),
        scale=anim_vec2([
            (0, (100, 100), EASE_LINEAR),
            (16, (100, 100), EASE_POP),
            (24, (110, 86), EASE_SPRING),
            (36, (100, 100), None),
        ]),
        shapes=[
            gr([
                sh_static(tray_v, closed=True),
                st("#0EA5E9", width=2.0, sid="color.primary", opacity=active_stroke_opacity()),
                gloss_gf((-8, 0), (8, 9), top_alpha=0.34, bottom_alpha=0.18, bottom_hex="#0369A1"),
                fl("#0EA5E9", sid="color.primary", opacity=active_fill_opacity()),
            ])
        ],
    )

    return make_comp(
        "inbox",
        layers=[tray, letter],
        slots={
            "color.primary": "#0EA5E9",
            "color.secondary": "#10B981",
            "color.accent": "#38BDF8",
            "color.surface": "#F8FAFC",
        },
        stateful=True,
        active_frame=36,
    )


def icon_calendar() -> dict[str, Any]:
    """Coral header bar + crisp page flip revealing popping golden date dot."""
    root = null_layer(
        ind=10,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (106, 94), EASE_POP),
            (22, (98, 104), EASE_SPRING),
            (36, (100, 100), None),
        ]),
    )

    # Top rings
    rings = shape_layer(
        ind=1,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                rc((-4.8, -8.8), (2.2, 4.2), 1.1),
                rc((4.8, -8.8), (2.2, 4.2), 1.1),
                fl("#64748B", sid="color.secondary"),
            ])
        ],
    )

    # Golden highlighted date dot popping on calendar grid!
    date_dot = shape_layer(
        ind=2,
        parent=10,
        pos=(3.6, 4.2),
        scale=anim_vec2([
            (0, (70, 70), EASE_IN),
            (10, (40, 40), EASE_POP),
            (24, (130, 130), EASE_SPRING),
            (36, (108, 108), EASE_IN_OUT),
            (58, (70, 70), None),
        ]),
        shapes=[
            gr([el((0.0, 0.0), (4.4, 4.4)), fl("#F59E0B", sid="color.accent")]),
        ],
    )

    # Subtle other grid dots
    grid_dots = shape_layer(
        ind=3,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                el((-4.4, 0.6), (2.2, 2.2)),
                el((0.0, 0.6), (2.2, 2.2)),
                el((4.4, 0.6), (2.2, 2.2)),
                el((-4.4, 4.8), (2.2, 2.2)),
                el((0.0, 4.8), (2.2, 2.2)),
                fl("#94A3B8", sid="color.secondary", opacity=60),
            ])
        ],
    )

    # Coral header bar
    header = shape_layer(
        ind=4,
        parent=10,
        pos=(0, 0),
        shapes=[
            gr([
                rc((0.0, -5.6), (19.6, 5.8), 2.4),
                gloss_gf((-9, -8), (9, -3), top_alpha=0.30, bottom_alpha=0.14, bottom_hex="#9F1239"),
                fl("#F43F5E", sid="color.primary"),
            ])
        ],
    )

    # Crisp page body with slight vertical page-flip squeeze
    page = shape_layer(
        ind=5,
        parent=10,
        pos=(0.0, -3.0),
        anchor=(0.0, -3.0),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (12, (100, 78), EASE_POP),
            (26, (100, 104), EASE_SPRING),
            (36, (100, 100), None),
        ]),
        shapes=[
            gr([
                rc((0.0, 1.2), (19.6, 17.6), 3.0),
                st("#64748B", width=1.8, sid="color.secondary", opacity=anim_scalar([
                    (0, 90, EASE_OUT), (18, 45, EASE_LINEAR), (38, 45, EASE_OUT), (58, 90, None)
                ])),
                fl("#F8FAFC", sid="color.surface"),
            ])
        ],
    )

    return make_comp(
        "calendar",
        layers=[rings, date_dot, grid_dots, header, page, root],
        slots={
            "color.primary": "#F43F5E",
            "color.secondary": "#64748B",
            "color.accent": "#F59E0B",
            "color.surface": "#F8FAFC",
        },
        stateful=True,
        active_frame=36,
    )


def icon_bolt() -> dict[str, Any]:
    """Electric yellow-to-orange gradient lightning bolt zaps with crisp trim-path flash."""
    bolt_v = [
        (1.6, -10.2),
        (-7.6, 1.2),
        (-0.8, 1.2),
        (-2.4, 10.2),
        (7.6, -1.6),
        (0.6, -1.6),
    ]

    bolt_layer = shape_layer(
        ind=1,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (7, (88, 92), EASE_POP),
            (18, (115, 115), EASE_SPRING),
            (34, (102, 102), EASE_OUT),
            (60, (100, 100), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (7, -8, EASE_POP),
            (18, 7, EASE_SPRING),
            (34, 0, None),
        ]),
        shapes=[
            # Crisp electric white-gold trim flash zipping along edge!
            gr([
                sh_static(bolt_v, closed=True),
                tm(
                    start=anim_scalar([(0, 0, EASE_LINEAR), (10, 0, EASE_OUT), (32, 100, None)]),
                    end=anim_scalar([(0, 0, EASE_LINEAR), (6, 0, EASE_OUT), (22, 100, None)]),
                ),
                st("#FEF08A", width=2.4, sid="color.accent"),
            ]),
            # Main bolt body
            gr([
                sh_static(bolt_v, closed=True),
                st("#EA580C", width=2.0, sid="color.secondary", opacity=active_stroke_opacity()),
                gf((-4, -10), (4, 10), [(0.0, "#FDE047"), (0.55, "#F59E0B"), (1.0, "#EA580C")], opacity=active_fill_opacity()),
                fl("#F59E0B", sid="color.primary", opacity=active_fill_opacity()),
            ]),
        ],
    )

    return make_comp(
        "bolt",
        layers=[bolt_layer],
        slots={
            "color.primary": "#F59E0B",
            "color.secondary": "#EA580C",
            "color.accent": "#FEF08A",
            "color.surface": "#FFFBEB",
        },
        stateful=True,
        active_frame=36,
    )


def icon_apps() -> dict[str, Any]:
    """4 multicolor rounded squares stagger-scale and rotate crisply into place."""
    tiles = [
        (1, -5.0, -5.0, 0.0, "#3B82F6", "color.primary"),
        (2, 5.0, -5.0, 3.0, "#10B981", "color.secondary"),
        (3, -5.0, 5.0, 6.0, "#F59E0B", "color.accent"),
        (4, 5.0, 5.0, 9.0, "#EC4899", "color.surface"),
    ]
    layers: list[dict[str, Any]] = []
    for ind, tx, ty, delay, color, sid in tiles:
        layers.append(
            shape_layer(
                ind=ind,
                pos=(16.0 + tx, 16.0 + ty),
                scale=anim_vec2([
                    (0, (94, 94), EASE_IN_OUT),
                    (5 + delay, (72, 72), EASE_POP),
                    (19 + delay, (112, 112), EASE_SPRING),
                    (32 + delay, (100, 100), EASE_LINEAR),
                    (42, (100, 100), EASE_OUT),
                    (60, (94, 94), None),
                ]),
                rot=anim_scalar([
                    (0, 0, EASE_LINEAR),
                    (4 + delay, 0, EASE_POP),
                    (24 + delay, 90, EASE_LINEAR),
                    (42, 90, EASE_IN_OUT),
                    (60, 0, None),
                ]),
                shapes=[
                    gr([
                        rc((0.0, 0.0), (8.2, 8.2), 2.4),
                        st(color, width=1.9, sid=sid, opacity=active_stroke_opacity()),
                        gloss_gf((-4, -4), (4, 4), top_alpha=0.35, bottom_alpha=0.16),
                        fl(color, sid=sid, opacity=active_fill_opacity()),
                    ])
                ],
            )
        )

    return make_comp(
        "apps",
        layers=layers,
        slots={
            "color.primary": "#3B82F6",
            "color.secondary": "#10B981",
            "color.accent": "#F59E0B",
            "color.surface": "#EC4899",
        },
        stateful=True,
        active_frame=36,
    )


NAV_ICONS_B: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("profile", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_profile()),
    ("settings", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_settings()),
    ("inbox", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_inbox()),
    ("calendar", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_calendar()),
    ("bolt", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_bolt()),
    ("apps", {"category": "navigation", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_apps()),
]
