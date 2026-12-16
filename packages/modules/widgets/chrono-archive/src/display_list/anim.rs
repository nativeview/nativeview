//! Graphics filters and continuous GPU animation primitives (`DlFilter`, `DlTiming`,
//! `DlEffectAnimation`) for iOS 27 `DisplayList`.

use crate::proto::ProtoWriter;

use super::paint::{write_cg_float, ColorHdr, DlImage, ShadowStyle, Vec2};
use super::sdf::DlFilterMask;

/// `GraphicsFilter` variants (Effect tag 9, `BackdropEffect` tag 3, & `SDFStyle.Group` tag 3).
#[derive(Debug, Clone)]
pub enum DlFilter {
    Blur { radius: f32, is_opaque: bool, dither: bool },
    Shadow(ShadowStyle),
    ColorMultiply(ColorHdr),
    Saturation(f64),
    Brightness(f64),
    Contrast(f64),
    Grayscale(f64),
    /// Filter tag 18: `VariableBlurStyle` alpha-masked progressive blur.
    VariableBlur { radius: f32, is_opaque: bool, dither: bool, mask: DlImage },
    /// Filter tag 21: `AlphaThreshold` (used with `CompositingGroup` + `Blur` for liquid metaballs).
    AlphaThreshold { color: ColorHdr, amount: f32 },
    /// Filter tag 22: `DisplacementMap` (`CAFilter(type="displacementMap")`, real optical lensing).
    DisplacementMap { mask: DlFilterMask, amount: f32 },
    /// Filter tag 23: `ChromaticAberrationMap` (`CAFilter(type="chromaticAberrationMap")`, RGB edge dispersion).
    ChromaticAberrationMap { mask: DlFilterMask, amount: f32 },
}

impl DlFilter {
    pub fn encode(&self, w: &mut ProtoWriter) {
        match self {
            Self::Blur { radius, is_opaque, dither } => {
                w.write_message(1, |m| {
                    write_cg_float(m, 1, *radius, true);
                    if *is_opaque {
                        m.write_bool(2, true);
                    }
                    if *dither {
                        m.write_bool(3, true);
                    }
                });
            }
            Self::Shadow(s) => w.write_message(2, |m| s.encode(m)),
            Self::ColorMultiply(c) => w.write_message(5, |m| c.encode(m)),
            Self::Saturation(amount) => w.write_f64(7, *amount),
            Self::Brightness(amount) => w.write_f64(8, *amount),
            Self::Contrast(amount) => w.write_f64(9, *amount),
            Self::Grayscale(amount) => w.write_f64(12, *amount),
            Self::VariableBlur { radius, is_opaque, dither, mask } => {
                w.write_message(18, |m| {
                    write_cg_float(m, 1, *radius, true);
                    if *is_opaque {
                        m.write_bool(2, true);
                    }
                    if *dither {
                        m.write_bool(3, true);
                    }
                    m.write_message(4, |mm| {
                        mm.write_message(1, |im| mask.encode(im));
                    });
                });
            }
            Self::AlphaThreshold { color, amount } => {
                w.write_message(21, |m| {
                    m.write_message(1, |cm| color.encode(cm));
                    if (*amount - 0.5).abs() > 1e-5 {
                        m.write_f32(2, *amount);
                    }
                });
            }
            Self::DisplacementMap { mask, amount } => {
                w.write_message(22, |m| {
                    m.write_message(1, |mm| mask.encode(mm));
                    write_cg_float(m, 2, *amount, true);
                });
            }
            Self::ChromaticAberrationMap { mask, amount } => {
                w.write_message(23, |m| {
                    m.write_message(1, |mm| mask.encode(mm));
                    write_cg_float(m, 2, *amount, true);
                });
            }
        }
    }
}

/// `CodableAnimation` curve + modifiers for continuous 60/120fps `_ArchivedViewHost` animations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DlTiming {
    pub duration_s: f64,
    /// Optional cubic-bezier `(p1x, p1y, p2x, p2y)` (`None` = linear).
    pub bezier: Option<(f64, f64, f64, f64)>,
    pub delay_s: f64,
    /// `None` = infinite (`RepeatAnimation` with `repeatCount` omitted!).
    pub repeat_count: Option<i64>,
    pub autoreverses: bool,
    pub speed: f64,
}

impl DlTiming {
    /// Infinite smooth ease-in-out ping-pong loop (`repeatCount: nil`, `autoreverses: true`).
    pub const fn infinite_ease_in_out(duration_s: f64, autoreverses: bool) -> Self {
        Self {
            duration_s,
            bezier: Some((0.42, 0.0, 0.58, 1.0)),
            delay_s: 0.0,
            repeat_count: None,
            autoreverses,
            speed: 1.0,
        }
    }

    pub fn encode(&self, w: &mut ProtoWriter) {
        // Base BezierAnimation (tag 1)
        w.write_message(1, |m| {
            m.write_f64(1, self.duration_s.max(0.01));
            if let Some((p1x, p1y, p2x, p2y)) = self.bezier {
                m.write_message(2, |c| {
                    if p1x != 0.0 {
                        c.write_f64(1, p1x);
                    }
                    if p1y != 0.0 {
                        c.write_f64(2, p1y);
                    }
                    if (p2x - 1.0).abs() > 1e-9 {
                        c.write_f64(3, p2x);
                    }
                    if (p2y - 1.0).abs() > 1e-9 {
                        c.write_f64(4, p2y);
                    }
                });
            }
        });
        if self.delay_s > 0.0 {
            w.write_f64(4, self.delay_s);
        }
        // RepeatAnimation (tag 5): omit field 1 for repeatCount == nil (infinite!)
        let should_repeat =
            self.repeat_count.is_none() || self.repeat_count.is_some_and(|c| c != 1);
        if should_repeat {
            w.write_message(5, |m| {
                if let Some(count) = self.repeat_count {
                    m.write_sint64(1, count);
                }
                if self.autoreverses {
                    m.write_bool(2, true);
                }
            });
        }
        if (self.speed - 1.0).abs() > 1e-6 && self.speed > 0.0 {
            w.write_f64(6, self.speed);
        }
    }
}

/// `CodableEffectAnimation` (Effect tag 11) continuous GPU animation primitives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DlEffectAnimation {
    Offset { from: Vec2, to: Vec2, timing: DlTiming, size: Vec2 },
    Scale { from: Vec2, to: Vec2, anchor: Vec2, timing: DlTiming, size: Vec2 },
    Rotation { from_rad: f64, to_rad: f64, anchor: Vec2, timing: DlTiming, size: Vec2 },
    Opacity { from: f32, to: f32, timing: DlTiming, size: Vec2 },
}

impl DlEffectAnimation {
    pub fn encode(&self, w: &mut ProtoWriter) {
        match *self {
            Self::Offset { from, to, timing, size } => {
                w.write_message(1, |m| {
                    m.write_message(1, |e| e.write_message(1, |s| from.encode(s)));
                    m.write_message(2, |e| e.write_message(1, |s| to.encode(s)));
                    m.write_message(3, |a| timing.encode(a));
                });
                if size.x > 0.0 || size.y > 0.0 {
                    w.write_message(5, |m| size.encode(m));
                }
            }
            Self::Scale { from, to, anchor, timing, size } => {
                w.write_message(2, |m| {
                    m.write_message(1, |e| {
                        e.write_message(1, |s| from.encode(s));
                        if (anchor.x - 0.5).abs() > 1e-5 || (anchor.y - 0.5).abs() > 1e-5 {
                            e.write_message(2, |a| anchor.encode(a));
                        }
                    });
                    m.write_message(2, |e| {
                        e.write_message(1, |s| to.encode(s));
                        if (anchor.x - 0.5).abs() > 1e-5 || (anchor.y - 0.5).abs() > 1e-5 {
                            e.write_message(2, |a| anchor.encode(a));
                        }
                    });
                    m.write_message(3, |a| timing.encode(a));
                });
                if size.x > 0.0 || size.y > 0.0 {
                    w.write_message(5, |m| size.encode(m));
                }
            }
            Self::Rotation { from_rad, to_rad, anchor, timing, size } => {
                w.write_message(3, |m| {
                    m.write_message(1, |e| {
                        if from_rad != 0.0 {
                            e.write_f64(1, from_rad);
                        }
                        if (anchor.x - 0.5).abs() > 1e-5 || (anchor.y - 0.5).abs() > 1e-5 {
                            e.write_message(2, |a| anchor.encode(a));
                        }
                    });
                    m.write_message(2, |e| {
                        if to_rad != 0.0 {
                            e.write_f64(1, to_rad);
                        }
                        if (anchor.x - 0.5).abs() > 1e-5 || (anchor.y - 0.5).abs() > 1e-5 {
                            e.write_message(2, |a| anchor.encode(a));
                        }
                    });
                    m.write_message(3, |a| timing.encode(a));
                });
                if size.x > 0.0 || size.y > 0.0 {
                    w.write_message(5, |m| size.encode(m));
                }
            }
            Self::Opacity { from, to, timing, size } => {
                w.write_message(4, |m| {
                    m.write_message(1, |e| {
                        if (from - 1.0).abs() > 1e-5 {
                            e.write_f32(1, from);
                        }
                    });
                    m.write_message(2, |e| {
                        if (to - 1.0).abs() > 1e-5 {
                            e.write_f32(1, to);
                        }
                    });
                    m.write_message(3, |a| timing.encode(a));
                });
                if size.x > 0.0 || size.y > 0.0 {
                    w.write_message(5, |m| size.encode(m));
                }
            }
        }
    }
}
