"""Reusable Lottie 2.0 effect helpers (inverted-alpha slash mattes, dual-state opacity)."""

from __future__ import annotations

from typing import Any

from lottie_kit import (
    EASE_IN,
    EASE_IN_OUT,
    EASE_LINEAR,
    EASE_OUT,
    EASE_SNAP,
    anim_scalar,
    gr,
    sh_static,
    shape_layer,
    st,
    tm,
)


def active_fill_opacity() -> dict[str, Any]:
    """Dual-state fill opacity: subtle 22% at rest (0), blooms to 100% by 20..38 (active 36), back to 22% at 60."""
    return anim_scalar([
        (0, 22, EASE_OUT),
        (16, 100, EASE_LINEAR),
        (38, 100, EASE_IN_OUT),
        (56, 22, None),
    ])


def active_stroke_opacity() -> dict[str, Any]:
    """Outline crisp at rest (100%), softens slightly (30%) when vibrant fill takes over, restores at 60."""
    return anim_scalar([
        (0, 100, EASE_OUT),
        (16, 30, EASE_LINEAR),
        (38, 30, EASE_IN_OUT),
        (56, 100, None),
    ])


def slash_matte_layers(
    ind_matte: int,
    ind_slash: int,
    slash_color: str,
    slash_sid: str = "color.accent",
    t_draw_start: float = 8.0,
    t_draw_end: float = 24.0,
    t_erase_start: float = 40.0,
    t_erase_end: float = 54.0,
    x0: float = -9.5,
    y0: float = -9.5,
    x1: float = 9.5,
    y1: float = 9.5,
    slash_w: float = 2.4,
    cutout_w: float = 5.0,
    rest_slashed: bool = True,
    op: float = 60.0,
) -> tuple[dict[str, Any], dict[str, Any]]:
    """Creates an inverted-alpha matte layer + matching visible diagonal slash layer.

    When `rest_slashed=True`, frame 0 shows the clean slashed icon (for `-off` icons), then
    `action` retracts & re-slashes with spring punch (or animates clean draw-on + bounce).
    """
    if rest_slashed:
        # Frame 0: clean slashed state (100%).
        # Frame 6..18: quick swoosh retract -> re-draw 0 -> 100% by frame 34 with crisp overshoot!
        end_track = anim_scalar(
            [
                (0, 100, EASE_IN),
                (10, 0, EASE_SNAP),
                (14, 0, EASE_OUT),
                (30, 100, EASE_LINEAR),
                (op, 100, None),
            ]
        )
        op_track = anim_scalar(
            [
                (0, 100, EASE_LINEAR),
                (9, 100, EASE_OUT),
                (10, 0, EASE_LINEAR),
                (14, 0, EASE_OUT),
                (15, 100, EASE_LINEAR),
                (op, 100, None),
            ]
        )
    else:
        end_track = anim_scalar(
            [
                (0, 0, EASE_LINEAR),
                (t_draw_start, 0, EASE_OUT),
                (t_draw_end, 100, EASE_LINEAR),
                (t_erase_start, 100, EASE_IN),
                (t_erase_end, 0, EASE_LINEAR),
                (op, 0, None),
            ]
        )
        op_track = anim_scalar(
            [
                (0, 0, EASE_LINEAR),
                (t_draw_start, 0, EASE_OUT),
                (t_draw_start + 1, 100, EASE_LINEAR),
                (t_erase_end - 1, 100, EASE_OUT),
                (t_erase_end, 0, EASE_LINEAR),
                (op, 0, None),
            ]
        )

    matte = shape_layer(
        ind=ind_matte,
        td=1,
        op=op,
        nm="slash_matte",
        shapes=[
            gr(
                [
                    sh_static([(x0, y0), (x1, y1)], closed=False),
                    tm(start=0.0, end=end_track),
                    st("#FFFFFF", width=cutout_w, opacity=op_track, cap=2, join=2),
                ]
            )
        ],
    )
    visible = shape_layer(
        ind=ind_slash,
        op=op,
        nm="slash_stroke",
        shapes=[
            gr(
                [
                    sh_static([(x0, y0), (x1, y1)], closed=False),
                    tm(start=0.0, end=end_track),
                    st(slash_color, width=slash_w, sid=slash_sid, opacity=op_track, cap=2, join=2),
                ]
            )
        ],
    )
    return matte, visible
