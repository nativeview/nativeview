//! Reactive [`ColorAreaHandle`] and [`use_color_area`] state controller preserving HSV hue
//! across `S = 0` / `V = 0` singularities, keeping active text drafts unexpanded while typing,
//! and performing zero heap allocations on steady-state drag updates.

use nativeview_abi::ColorRgba;
use nativeview_reactive::{LocalSignal, Signal};

use crate::components::color_area_picker::model::{
    ColorAreaFormat, ColorHsva, color_rgba_to_hsva, format_color_in_format, format_hex_string,
    pack_color_rgba, parse_color_input,
};

/// Copyable reactive handle driving [`crate::ColorAreaPicker`].
#[derive(Clone, Copy)]
pub struct ColorAreaHandle {
    hsva: LocalSignal<ColorHsva>,
    /// Settled HSVA updated when not actively dragging (on drag end, keyboard steps, commits),
    /// keeping string-formatted ARIA valuetext / input readouts 0-alloc during pointer drags.
    settled_hsva: LocalSignal<ColorHsva>,
    supports_alpha: Signal<bool>,
    format: LocalSignal<ColorAreaFormat>,
    /// `Some(draft)` only while the user is actively typing in the value field, so shorthand like
    /// `#abc` is never expanded mid-edit and pointer drags allocate zero `String`s.
    active_draft: LocalSignal<Option<String>>,
    dragging: Signal<bool>,
}

/// Allocates a scope-owned [`ColorAreaHandle`] initialized from `initial` [`ColorRgba`].
pub fn use_color_area(initial: ColorRgba, supports_alpha: bool) -> ColorAreaHandle {
    let hsva = color_rgba_to_hsva(apply_alpha_policy(initial, supports_alpha), 215.0);
    ColorAreaHandle {
        hsva: LocalSignal::new(hsva),
        settled_hsva: LocalSignal::new(hsva),
        supports_alpha: Signal::new(supports_alpha),
        format: LocalSignal::new(ColorAreaFormat::Hex),
        active_draft: LocalSignal::new(None),
        dragging: Signal::new(false),
    }
}

/// Forces `color` opaque when the picker does not expose alpha.
#[inline]
fn apply_alpha_policy(color: ColorRgba, supports_alpha: bool) -> ColorRgba {
    if supports_alpha {
        color
    } else {
        color.with_alpha(255)
    }
}

impl ColorAreaHandle {
    /// Normalizes `color` to this picker's alpha policy (reactive): opaque unless alpha is
    /// supported, so external colors compare equal to [`Self::color`].
    #[inline]
    pub fn normalize(&self, color: ColorRgba) -> ColorRgba {
        apply_alpha_policy(color, self.supports_alpha.get())
    }

    /// Current continuous [`ColorHsva`] (reactive; updates at drag rate).
    #[inline]
    pub fn hsva(&self) -> ColorHsva {
        self.hsva.get()
    }

    /// Settled [`ColorHsva`] updated outside continuous drag ticks (for string-formatted ARIA
    /// `aria-valuetext` and text readout bindings without per-move `String` allocations).
    #[inline]
    pub fn settled_hsva(&self) -> ColorHsva {
        self.settled_hsva.get()
    }

    /// Settled [`ColorRgba`] (reactive; updates on drag end, keyboard steps, and external sets).
    #[inline]
    pub fn settled_color(&self) -> ColorRgba {
        self.normalize(self.settled_hsva.get().to_rgba())
    }

    /// Current continuous [`ColorHsva`] without tracking.
    #[inline]
    pub fn hsva_untracked(&self) -> ColorHsva {
        self.hsva.with_untracked(|c| *c)
    }

    /// Current resolved [`ColorRgba`] (reactive).
    #[inline]
    pub fn color(&self) -> ColorRgba {
        self.normalize(self.hsva.get().to_rgba())
    }

    /// Current resolved [`ColorRgba`] without tracking.
    #[inline]
    pub fn color_untracked(&self) -> ColorRgba {
        apply_alpha_policy(
            self.hsva.with_untracked(|h| h.to_rgba()),
            self.supports_alpha.peek(),
        )
    }

    /// Active textual input format (`Hex`, `Rgb`, `Hsl`, or `Oklch`).
    #[inline]
    pub fn format(&self) -> ColorAreaFormat {
        self.format.get()
    }

    /// Switches the active textual format and clears any pending raw edit draft.
    #[inline]
    pub fn set_format(&self, fmt: ColorAreaFormat) {
        self.active_draft.set(None);
        self.format.set(fmt);
    }

    /// Updates whether alpha is exposed (`false` forces opacity to `1.0`).
    pub fn set_supports_alpha(&self, supports_alpha: bool) {
        self.supports_alpha.set(supports_alpha);
        if !supports_alpha {
            let cur = self.hsva_untracked();
            if (cur.a - 1.0).abs() > 1e-4 {
                self.set_hsva(ColorHsva::new(cur.h, cur.s, cur.v, 1.0));
            }
        }
    }

    /// Current text displayed in the color value input (active edit draft if typing, else
    /// canonical formatting of [`Self::settled_color`] so pointer drags stay 0-alloc).
    #[must_use]
    pub fn display_text(&self) -> String {
        if let Some(draft) = self.active_draft.get() {
            return draft;
        }
        format_color_in_format(
            self.settled_color(),
            self.format.get(),
            self.supports_alpha.get(),
        )
    }

    /// Current text inside the hex input box (reactive; preserves active edit draft).
    #[inline]
    pub fn hex_draft(&self) -> String {
        self.active_draft
            .get()
            .unwrap_or_else(|| format_hex_string(self.settled_color(), self.supports_alpha.get()))
    }

    /// Updates the raw text draft while typing without canonicalizing or expanding shorthand.
    #[inline]
    pub fn set_hex_draft(&self, text: String) {
        self.active_draft.set(Some(text));
    }

    /// Whether any drag gesture (SV plane, hue, or alpha) is active.
    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.dragging.get()
    }

    /// Updates dragging state; ending a drag flushes `settled_hsva` so ARIA/text catch up once.
    #[inline]
    pub fn set_dragging(&self, active: bool) {
        let was = self.dragging.peek();
        if was != active {
            self.dragging.set(active);
        }
        if !active && was {
            self.settled_hsva.set(self.hsva_untracked());
        }
    }

    /// Sets the HSVA value directly with zero heap allocations on steady-state drags.
    pub fn set_hsva(&self, next: ColorHsva) -> ColorRgba {
        let supports = self.supports_alpha.peek();
        let sanitized = ColorHsva::new(next.h, next.s, next.v, if supports { next.a } else { 1.0 });
        self.hsva.set(sanitized);
        if !self.dragging.peek() {
            self.settled_hsva.set(sanitized);
        }
        if self.active_draft.with_untracked(Option::is_some) {
            self.active_draft.set(None);
        }
        sanitized.to_rgba()
    }

    /// Syncs an external [`ColorRgba`] into this handle while preserving the current hue across
    /// `S = 0` / `V = 0` singularities.
    pub fn set_color(&self, color: ColorRgba) -> ColorRgba {
        let norm = apply_alpha_policy(color, self.supports_alpha.peek());
        let prev = self.hsva_untracked();
        if prev.to_rgba() == norm {
            return norm;
        }
        let next = color_rgba_to_hsva(norm, prev.h);
        self.hsva.set(next);
        if !self.dragging.peek() {
            self.settled_hsva.set(next);
        }
        if self.active_draft.with_untracked(Option::is_some) {
            self.active_draft.set(None);
        }
        norm
    }

    /// Applies `raw` while the user is typing: updates the color live when valid WITHOUT
    /// overwriting the active draft string (so `#abc` stays `#abc` until commit/blur).
    pub fn edit_text(&self, raw: String) -> Option<ColorRgba> {
        let supports = self.supports_alpha.peek();
        let parsed = parse_color_input(&raw, supports);
        self.active_draft.set(Some(raw));
        if let Some(norm) = parsed {
            let prev = self.hsva_untracked();
            if prev.to_rgba() != norm {
                let next = color_rgba_to_hsva(norm, prev.h);
                self.hsva.set(next);
                self.settled_hsva.set(next);
            }
            return Some(norm);
        }
        None
    }

    /// Commits `raw` (on Enter/blur), canonicalizing the field back to the active format on
    /// success or reverting to the current color on invalid input.
    pub fn commit_text(&self, raw: &str) -> Option<ColorRgba> {
        let supports = self.supports_alpha.peek();
        let parsed = parse_color_input(raw, supports);
        self.active_draft.set(None);
        parsed.map(|c| self.set_color(c))
    }

    /// Attempts to parse `raw` (hex, RGB, HSL, or OKLCH) and apply it, canonicalizing the draft.
    pub fn try_apply_text(&self, raw: &str) -> Option<ColorRgba> {
        self.commit_text(raw)
    }

    /// Reverts any in-progress draft back to the canonical formatting of the current color.
    pub fn reset_hex_draft(&self) {
        self.active_draft.set(None);
    }

    /// Returns the raw pending draft if the user is mid-edit.
    #[inline]
    pub fn pending_draft_untracked(&self) -> Option<String> {
        self.active_draft.with_untracked(Clone::clone)
    }

    /// Updates a single RGB/A numeric channel (`0..=255` for R/G/B, `0..=100` for alpha %).
    pub fn set_channel(&self, channel: char, value: u8) -> ColorRgba {
        let cur = self.color_untracked();
        let next = match channel {
            'r' | 'R' => pack_color_rgba(value, cur.g, cur.b, cur.a),
            'g' | 'G' => pack_color_rgba(cur.r, value, cur.b, cur.a),
            'b' | 'B' => pack_color_rgba(cur.r, cur.g, value, cur.a),
            'a' | 'A' => {
                let a = ((f32::from(value.min(100)) / 100.0) * 255.0).round() as u8;
                pack_color_rgba(cur.r, cur.g, cur.b, a)
            }
            _ => cur,
        };
        self.set_color(next)
    }
}
