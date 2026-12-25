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

def icon_check_circle() -> dict[str, Any]:
    """Emerald gradient circle pops + crisp white checkmark draws on cleanly via trim path."""
    check = shape_layer(
        ind=1,
        shapes=[
            gr([
                sh_static([(-4.6, 0.4), (-1.2, 3.8), (5.0, -3.4)], closed=False),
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
                st("#FFFFFF", width=2.6, sid="color.surface"),
            ])
        ],
    )

    circle = shape_layer(
        ind=2,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (88, 88), EASE_POP),
            (22, (110, 110), EASE_SPRING),
            (38, (100, 100), None),
        ]),
        shapes=[
            specular_pill((-4.2, -5.2), (4.4, 1.7), rot=-32, opacity=42),
            gr([
                el((0.0, 0.0), (20.4, 20.4)),
                gf((-8, -8), (8, 8), [(0.0, "#34D399"), (1.0, "#059669")], alpha_stops=[(0.0, 0.55), (1.0, 0.55)]),
                fl("#10B981", sid="color.primary"),
            ]),
        ],
    )

    ring = shape_layer(
        ind=3,
        scale=anim_vec2([(0, (92, 92), EASE_LINEAR), (12, (92, 92), EASE_OUT), (34, (118, 118), None)]),
        opacity=anim_scalar([(0, 0, EASE_LINEAR), (12, 0, EASE_OUT), (18, 65, EASE_OUT), (36, 0, None)]),
        shapes=[gr([el((0.0, 0.0), (20.0, 20.0)), st("#34D399", width=1.6, sid="color.accent")])],
    )

    return make_comp(
        "check-circle",
        layers=[check, circle, ring],
        slots={
            "color.primary": "#10B981",
            "color.secondary": "#059669",
            "color.accent": "#34D399",
            "color.surface": "#FFFFFF",
        },
    )


def icon_alert_circle() -> dict[str, Any]:
    """Crimson/coral circle shakes subtly + exclamation bar & dot pop with stagger."""
    root = null_layer(
        ind=10,
        pos=anim_vec2([
            (0, (16.0, 16.0), EASE_IN_OUT),
            (7, (13.6, 16.0), EASE_IN_OUT),
            (13, (18.2, 16.0), EASE_IN_OUT),
            (19, (14.4, 16.0), EASE_IN_OUT),
            (25, (17.2, 16.0), EASE_OUT),
            (32, (16.0, 16.0), None),
        ]),
    )

    mark = shape_layer(
        ind=1,
        parent=10,
        pos=(0, 0),
        shapes=[
            # Exclamation stem
            gr(
                [rc((0.0, -2.0), (2.5, 6.8), 1.25), fl("#FFFFFF", sid="color.surface")],
                scale=anim_vec2([(0, (100, 100), EASE_POP), (16, (116, 118), EASE_SPRING), (34, (100, 100), None)]),
            ),
            # Exclamation dot (staggered 4f)
            gr(
                [el((0.0, 4.4), (2.7, 2.7)), fl("#FFFFFF", sid="color.surface")],
                scale=anim_vec2([(0, (100, 100), EASE_LINEAR), (4, (100, 100), EASE_POP), (20, (124, 124), EASE_SPRING), (38, (100, 100), None)]),
            ),
        ],
    )

    circle = shape_layer(
        ind=2,
        parent=10,
        pos=(0, 0),
        shapes=[
            specular_pill((-4.2, -5.2), (4.2, 1.6), rot=-32, opacity=42),
            gr([
                el((0.0, 0.0), (20.4, 20.4)),
                gloss_gf((-8, -8), (8, 8), top_alpha=0.35, bottom_alpha=0.22, bottom_hex="#991B1B"),
                fl("#EF4444", sid="color.primary"),
            ]),
        ],
    )

    ring = shape_layer(
        ind=3,
        scale=anim_vec2([(0, (92, 92), EASE_LINEAR), (8, (92, 92), EASE_OUT), (32, (118, 118), None)]),
        opacity=anim_scalar([(0, 0, EASE_LINEAR), (8, 0, EASE_OUT), (14, 70, EASE_OUT), (34, 0, None)]),
        shapes=[gr([el((0.0, 0.0), (20.0, 20.0)), st("#FCA5A5", width=1.6, sid="color.accent")])],
    )

    return make_comp(
        "alert-circle",
        layers=[mark, circle, ring, root],
        slots={
            "color.primary": "#EF4444",
            "color.secondary": "#DC2626",
            "color.accent": "#FCA5A5",
            "color.surface": "#FFFFFF",
        },
    )


def icon_lock() -> dict[str, Any]:
    """Golden padlock body + steel shackle unlocks with spring bounce and clicks cleanly shut."""
    # Padlock body at bottom: rc((0, 3.4), (16.4, 12.6), 3.0)
    body = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 16.0), EASE_IN_OUT),
            (10, (16.0, 16.6), EASE_POP),
            (24, (16.0, 15.8), EASE_LINEAR),
            (40, (16.0, 15.8), EASE_POP),
            (48, (16.0, 16.8), EASE_SPRING),
            (60, (16.0, 16.0), None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (10, (106, 94), EASE_POP),
            (24, (100, 100), EASE_LINEAR),
            (44, (100, 100), EASE_POP),
            (50, (108, 92), EASE_SPRING),
            (60, (100, 100), None),
        ]),
        shapes=[
            specular_pill((-4.4, -0.4), (4.2, 1.4), rot=0, opacity=45),
            # Keyhole
            gr([
                el((0.0, 2.4), (3.0, 3.0)),
                rc((0.0, 4.6), (1.7, 3.2), 0.8),
                fl("#92400E", sid="color.accent"),
            ]),
            gr([
                rc((0.0, 3.4), (16.4, 12.4), 3.2),
                gloss_gf((-7, -2), (7, 9), top_alpha=0.35, bottom_alpha=0.20, bottom_hex="#B45309"),
                fl("#F59E0B", sid="color.primary"),
            ]),
        ],
    )

    # Steel U-shackle lifts & swings open at active (frame 36), clicks shut by 60!
    shackle_v = [(-4.4, -1.6), (-4.4, -5.6), (0.0, -9.6), (4.4, -5.6), (4.4, -1.6)]
    shackle_i = [(0, 0), (0, 0), (-2.4, 0), (0, -2.2), (0, 0)]
    shackle_o = [(0, 0), (0, -2.2), (2.4, 0), (0, 0), (0, 0)]

    shackle = shape_layer(
        ind=2,
        pos=anim_vec2([
            (0, (16.0, 16.0), EASE_POP),
            (18, (16.0, 13.0), EASE_SPRING),
            (38, (16.0, 13.0), EASE_IN),
            (48, (16.0, 16.4), EASE_OUT),
            (60, (16.0, 16.0), None),
        ]),
        rot=anim_scalar([
            (0, 0, EASE_POP),
            (18, -14, EASE_SPRING),
            (38, -12, EASE_IN),
            (48, 0, None),
        ]),
        anchor=(4.4, -1.6),
        shapes=[
            gr([
                sh_static(shackle_v, shackle_i, shackle_o, closed=False),
                st("#64748B", width=2.6, sid="color.secondary"),
            ])
        ],
    )
    # Fix anchor/pos offset so shackle sits centered at (16, 16) when unrotated
    shackle["ks"]["p"] = anim_vec2([
        (0, (20.4, 14.4), EASE_POP),
        (18, (20.4, 11.8), EASE_SPRING),
        (38, (20.4, 11.8), EASE_IN),
        (48, (20.4, 14.6), EASE_OUT),
        (60, (20.4, 14.4), None),
    ])

    return make_comp(
        "lock",
        layers=[body, shackle],
        slots={
            "color.primary": "#F59E0B",
            "color.secondary": "#64748B",
            "color.accent": "#92400E",
            "color.surface": "#FEF3C7",
        },
        stateful=True,
        active_frame=36,
    )


def icon_mic_off() -> dict[str, Any]:
    """Indigo microphone + coral diagonal slash with inverted-alpha matte clean cutout."""
    matte, slash = slash_matte_layers(ind_matte=2, ind_slash=1, slash_color="#F43F5E", slash_sid="color.accent")

    mic = shape_layer(
        ind=3,
        tt=2,
        tp=2,
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (12, -6, EASE_POP),
            (26, 7, EASE_SPRING),
            (40, -2, EASE_OUT),
            (60, 0, None),
        ]),
        shapes=[
            # Specular on capsule
            specular_pill((-1.4, -5.8), (1.3, 3.2), rot=0, opacity=42),
            # Mic capsule
            gr([
                rc((0.0, -3.4), (6.6, 11.4), 3.3),
                gloss_gf((-3, -9), (3, 2), top_alpha=0.35, bottom_alpha=0.18, bottom_hex="#312E81"),
                fl("#6366F1", sid="color.primary"),
            ]),
            # U-cradle arc + stand + base
            gr([
                sh_arc(0.0, -2.0, 6.2, 6.2, 12, 168, segments=2),
                sh_static([(0.0, 4.2), (0.0, 8.6)], closed=False),
                sh_static([(-3.8, 8.6), (3.8, 8.6)], closed=False),
                st("#64748B", width=2.2, sid="color.secondary"),
            ]),
        ],
    )

    return make_comp(
        "mic-off",
        layers=[slash, matte, mic],
        slots={
            "color.primary": "#6366F1",
            "color.secondary": "#64748B",
            "color.accent": "#F43F5E",
            "color.surface": "#E0E7FF",
        },
        stateful=True,
        active_frame=36,
    )


def icon_bell_off() -> dict[str, Any]:
    """Amber bell + coral diagonal slash with inverted-alpha matte clean cutout."""
    matte, slash = slash_matte_layers(ind_matte=2, ind_slash=1, slash_color="#F43F5E", slash_sid="color.accent")
    dome_v = [(0.0, -8.2), (6.4, -2.4), (8.2, 5.0), (-8.2, 5.0), (-6.4, -2.4)]
    dome_i = [(-3.8, 0.0), (0.0, -3.2), (-0.8, -1.6), (0.0, 0.0), (0.0, 3.2)]
    dome_o = [(3.8, 0.0), (0.0, 3.2), (0.0, 0.0), (0.8, -1.6), (0.0, -3.2)]

    bell = shape_layer(
        ind=3,
        tt=2,
        tp=2,
        rot=anim_scalar([
            (0, 0, EASE_IN_OUT),
            (10, -10, EASE_POP),
            (24, 9, EASE_SPRING),
            (38, -3, EASE_OUT),
            (60, 0, None),
        ]),
        shapes=[
            specular_pill((-3.0, -3.6), (1.5, 3.6), rot=14, opacity=45),
            gr([el((0.0, -8.8), (2.8, 2.8)), fl("#D97706", sid="color.secondary")]),
            gr([
                sh_static(dome_v, dome_i, dome_o, closed=True),
                gloss_gf((-6, -7), (6, 5), top_alpha=0.35, bottom_alpha=0.18, bottom_hex="#B45309"),
                fl("#F59E0B", sid="color.primary"),
            ]),
            gr([rc((0.0, 5.2), (17.6, 2.2), 1.1), fl("#F59E0B", sid="color.primary")]),
            gr([el((0.0, 7.6), (4.4, 4.4)), fl("#D97706", sid="color.secondary")]),
        ],
    )

    return make_comp(
        "bell-off",
        layers=[slash, matte, bell],
        slots={
            "color.primary": "#F59E0B",
            "color.secondary": "#D97706",
            "color.accent": "#F43F5E",
            "color.surface": "#FEF3C7",
        },
        stateful=True,
        active_frame=36,
    )


def icon_eye_off() -> dict[str, Any]:
    """Blue eye blinks/closes + coral diagonal slash with inverted-alpha matte cutout."""
    matte, slash = slash_matte_layers(ind_matte=2, ind_slash=1, slash_color="#F43F5E", slash_sid="color.accent")
    eye_v = [(-10.2, 0.0), (0.0, -6.6), (10.2, 0.0), (0.0, 6.6)]
    eye_i = [(-2.0, 2.6), (-4.6, 0.0), (2.0, -2.6), (4.6, 0.0)]
    eye_o = [(2.0, -2.6), (4.6, 0.0), (-2.0, 2.6), (-4.6, 0.0)]

    eye = shape_layer(
        ind=3,
        tt=2,
        tp=2,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (12, (104, 22), EASE_POP),
            (26, (100, 108), EASE_SPRING),
            (40, (100, 100), None),
        ]),
        shapes=[
            # Specular pupil glint
            gr([el((-1.2, -1.2), (1.8, 1.8)), fl("#FFFFFF", opacity=85)]),
            # Pupil
            gr([el((0.0, 0.0), (3.8, 3.8)), fl("#1E3A8A")]),
            # Cyan iris
            gr([el((0.0, 0.0), (7.6, 7.6)), fl("#0EA5E9", sid="color.secondary")]),
            # Eye outline + soft surface sclera
            gr([
                sh_static(eye_v, eye_i, eye_o, closed=True),
                st("#3B82F6", width=2.2, sid="color.primary"),
                fl("#E0F2FE", sid="color.surface"),
            ]),
        ],
    )

    return make_comp(
        "eye-off",
        layers=[slash, matte, eye],
        slots={
            "color.primary": "#3B82F6",
            "color.secondary": "#0EA5E9",
            "color.accent": "#F43F5E",
            "color.surface": "#E0F2FE",
        },
        stateful=True,
        active_frame=36,
    )


def icon_wifi_off() -> dict[str, Any]:
    """Cyan signal arcs + coral diagonal slash with inverted-alpha matte cutout."""
    matte, slash = slash_matte_layers(ind_matte=2, ind_slash=1, slash_color="#F43F5E", slash_sid="color.accent")

    wifi = shape_layer(
        ind=3,
        tt=2,
        tp=2,
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (12, (92, 92), EASE_POP),
            (26, (106, 106), EASE_SPRING),
            (42, (100, 100), None),
        ]),
        shapes=[
            # Outer arc
            gr([sh_arc(0.0, 6.2, 13.0, 13.0, 224, 316, segments=2), st("#06B6D4", width=2.3, sid="color.primary")]),
            # Mid arc
            gr([sh_arc(0.0, 6.2, 8.8, 8.8, 224, 316, segments=2), st("#06B6D4", width=2.3, sid="color.primary")]),
            # Inner arc
            gr([sh_arc(0.0, 6.2, 4.6, 4.6, 224, 316, segments=2), st("#0284C7", width=2.3, sid="color.secondary")]),
            # Bottom dot
            gr([el((0.0, 6.8), (3.4, 3.4)), fl("#0284C7", sid="color.secondary")]),
        ],
    )

    return make_comp(
        "wifi-off",
        layers=[slash, matte, wifi],
        slots={
            "color.primary": "#06B6D4",
            "color.secondary": "#0284C7",
            "color.accent": "#F43F5E",
            "color.surface": "#CFFAFE",
        },
        stateful=True,
        active_frame=36,
    )


def icon_volume() -> dict[str, Any]:
    """Teal speaker + 3 staggered sound wave arcs pulsing outward via trim path."""
    # Speaker cone on left x: -9.8..0.6, y: -7.4..7.4
    speaker_v = [(-9.6, -3.2), (-5.2, -3.2), (0.6, -7.8), (0.6, 7.8), (-5.2, 3.2), (-9.6, 3.2)]

    speaker = shape_layer(
        ind=1,
        pos=anim_vec2([
            (0, (16.0, 16.0), EASE_IN_OUT),
            (8, (15.0, 16.0), EASE_POP),
            (20, (16.8, 16.0), EASE_SPRING),
            (36, (16.0, 16.0), None),
        ]),
        scale=anim_vec2([
            (0, (100, 100), EASE_IN_OUT),
            (8, (92, 108), EASE_POP),
            (20, (108, 96), EASE_SPRING),
            (36, (100, 100), None),
        ]),
        shapes=[
            gr([
                sh_static(speaker_v, closed=True),
                gloss_gf((-9, -6), (1, 7), top_alpha=0.34, bottom_alpha=0.18, bottom_hex="#115E59"),
                fl("#14B8A6", sid="color.primary"),
            ]),
            gr([rc((-7.4, 0.0), (4.4, 6.4), 1.4), fl("#0D9488", sid="color.secondary")]),
        ],
    )

    # 3 staggered sound wave arcs on right (wider stagger so 25% shows vivid progressive ripple!)
    waves: list[dict[str, Any]] = []
    for idx, (rad, delay) in enumerate(((4.2, 0.0), (7.4, 5.5), (10.4, 11.0))):
        waves.append(
            shape_layer(
                ind=2 + idx,
                pos=(16.6, 16.0),
                scale=anim_vec2([
                    (0, (100, 100), EASE_IN_OUT),
                    (5 + delay, (70, 70), EASE_POP),
                    (18 + delay, (114, 114), EASE_SPRING),
                    (34 + delay, (100, 100), None),
                ]),
                shapes=[
                    gr([
                        sh_arc(0.0, 0.0, rad, rad, -42, 42, segments=2),
                        tm(
                            start=anim_scalar([(0, 0, EASE_IN), (5 + delay, 50, EASE_POP), (17 + delay, 0, None)]),
                            end=anim_scalar([(0, 100, EASE_IN), (5 + delay, 50, EASE_POP), (17 + delay, 100, None)]),
                        ),
                        st("#38BDF8", width=2.1, sid="color.accent"),
                    ])
                ],
            )
        )

    return make_comp(
        "volume",
        layers=[speaker, *waves],
        slots={
            "color.primary": "#14B8A6",
            "color.secondary": "#0D9488",
            "color.accent": "#38BDF8",
            "color.surface": "#CCFBF1",
        },
        stateful=True,
        active_frame=36,
    )


CONTROLS_ICONS_A: list[tuple[str, dict[str, Any], dict[str, Any]]] = [
    ("check-circle", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_check_circle()),
    ("alert-circle", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": False, "has_slots": True}, icon_alert_circle()),
    ("lock", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_lock()),
    ("mic-off", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_mic_off()),
    ("bell-off", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_bell_off()),
    ("eye-off", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_eye_off()),
    ("wifi-off", {"category": "controls", "mirror_rtl": False, "multicolor": True, "stateful": True, "has_slots": True}, icon_wifi_off()),
    ("volume", {"category": "controls", "mirror_rtl": True, "multicolor": True, "stateful": True, "has_slots": True}, icon_volume()),
]
