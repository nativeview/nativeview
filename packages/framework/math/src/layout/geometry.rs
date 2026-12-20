//! Stretchy delimiter vector geometry, path translation, and proportional glyph metrics.

use std::fmt::Write as _;

use super::{GlyphStyle, LayoutCtx, MathDrawItem};

pub(super) fn delimiter_width(delim: &str, height: f32, font_size: f32) -> f32 {
    if delim.is_empty() {
        return 0.0;
    }
    let scale = (height / font_size).clamp(1.0, 2.2);
    match delim {
        "|" => font_size * 0.24,
        "‖" => font_size * 0.36,
        "(" | ")" | "[" | "]" | "⌊" | "⌋" | "⌈" | "⌉" => font_size * (0.34 + 0.07 * scale),
        "{" | "}" | "⟨" | "⟩" => font_size * (0.42 + 0.08 * scale),
        _ => font_size * 0.42,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_delimiter(
    out: &mut Vec<MathDrawItem>,
    delim: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    stroke: f32,
    ctx: &LayoutCtx,
) {
    let x0 = (x + stroke * 0.6).min(x + w * 0.5);
    let x1 = (x + w - stroke * 0.6).max(x + w * 0.5);
    let xm = x + w * 0.5;
    let y0 = (y + stroke * 0.6).min(y + h * 0.5);
    let y1 = (y + h - stroke * 0.6).max(y + h * 0.5);
    let ym = y + h * 0.5;
    let d = match delim {
        "(" => format!("M {x1:.2} {y0:.2} Q {x0:.2} {ym:.2} {x1:.2} {y1:.2}"),
        ")" => format!("M {x0:.2} {y0:.2} Q {x1:.2} {ym:.2} {x0:.2} {y1:.2}"),
        "[" => format!("M {x1:.2} {y0:.2} L {x0:.2} {y0:.2} L {x0:.2} {y1:.2} L {x1:.2} {y1:.2}"),
        "]" => format!("M {x0:.2} {y0:.2} L {x1:.2} {y0:.2} L {x1:.2} {y1:.2} L {x0:.2} {y1:.2}"),
        "|" => format!("M {xm:.2} {y0:.2} L {xm:.2} {y1:.2}"),
        "‖" => {
            let a = (xm - stroke * 1.1).max(x0);
            let b = (xm + stroke * 1.1).min(x1);
            format!("M {a:.2} {y0:.2} L {a:.2} {y1:.2} M {b:.2} {y0:.2} L {b:.2} {y1:.2}")
        }
        "⌊" => format!("M {x0:.2} {y0:.2} L {x0:.2} {y1:.2} L {x1:.2} {y1:.2}"),
        "⌋" => format!("M {x1:.2} {y0:.2} L {x1:.2} {y1:.2} L {x0:.2} {y1:.2}"),
        "⌈" => format!("M {x1:.2} {y0:.2} L {x0:.2} {y0:.2} L {x0:.2} {y1:.2}"),
        "⌉" => format!("M {x0:.2} {y0:.2} L {x1:.2} {y0:.2} L {x1:.2} {y1:.2}"),
        "⟨" => format!("M {x1:.2} {y0:.2} L {x0:.2} {ym:.2} L {x1:.2} {y1:.2}"),
        "⟩" => format!("M {x0:.2} {y0:.2} L {x1:.2} {ym:.2} L {x0:.2} {y1:.2}"),
        "{" => {
            let q1 = y0 + (ym - y0) * 0.2;
            let q2 = ym - (ym - y0) * 0.2;
            let q3 = ym + (y1 - ym) * 0.2;
            let q4 = y1 - (y1 - ym) * 0.2;
            format!(
                "M {x1:.2} {y0:.2} Q {xm:.2} {y0:.2} {xm:.2} {q1:.2} L {xm:.2} {q2:.2} Q {xm:.2} {ym:.2} {x0:.2} {ym:.2} Q {xm:.2} {ym:.2} {xm:.2} {q3:.2} L {xm:.2} {q4:.2} Q {xm:.2} {y1:.2} {x1:.2} {y1:.2}"
            )
        }
        "}" => {
            let q1 = y0 + (ym - y0) * 0.2;
            let q2 = ym - (ym - y0) * 0.2;
            let q3 = ym + (y1 - ym) * 0.2;
            let q4 = y1 - (y1 - ym) * 0.2;
            format!(
                "M {x0:.2} {y0:.2} Q {xm:.2} {y0:.2} {xm:.2} {q1:.2} L {xm:.2} {q2:.2} Q {xm:.2} {ym:.2} {x1:.2} {ym:.2} Q {xm:.2} {ym:.2} {xm:.2} {q3:.2} L {xm:.2} {q4:.2} Q {xm:.2} {y1:.2} {x0:.2} {y1:.2}"
            )
        }
        _ => {
            out.push(MathDrawItem::Glyph {
                x,
                y: y + h * 0.76,
                text: delim.to_owned(),
                font_size: ctx.font_size,
                style: GlyphStyle::default(),
                color: ctx.color.clone(),
            });
            return;
        }
    };
    out.push(MathDrawItem::Path {
        d,
        stroke_width: stroke,
        fill: false,
        color: ctx.color.clone(),
    });
}

pub(super) fn translate_item(item: MathDrawItem, dx: f32, dy: f32) -> MathDrawItem {
    match item {
        MathDrawItem::Glyph {
            x,
            y,
            text,
            font_size,
            style,
            color,
        } => MathDrawItem::Glyph {
            x: x + dx,
            y: y + dy,
            text,
            font_size,
            style,
            color,
        },
        MathDrawItem::Rule {
            x,
            y,
            width,
            height,
            color,
        } => MathDrawItem::Rule {
            x: x + dx,
            y: y + dy,
            width,
            height,
            color,
        },
        MathDrawItem::Path {
            d,
            stroke_width,
            fill,
            color,
        } => MathDrawItem::Path {
            d: translate_svg_path(&d, dx, dy),
            stroke_width,
            fill,
            color,
        },
    }
}

fn translate_svg_path(d: &str, dx: f32, dy: f32) -> String {
    if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
        return d.to_owned();
    }
    let mut out = String::with_capacity(d.len() + 16);
    let mut expect_y = false;
    for (idx, token) in d.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        if matches!(token, "M" | "L" | "Q" | "C" | "Z") {
            out.push_str(token);
            expect_y = false;
        } else if let Ok(val) = token.parse::<f32>() {
            let shifted = if expect_y { val + dy } else { val + dx };
            let _ = write!(out, "{shifted:.2}");
            expect_y = !expect_y;
        } else {
            out.push_str(token);
        }
    }
    out
}

pub(super) fn operator_side_padding(op: &str) -> f32 {
    match op {
        "," | ";" | ":" | "∶" | "." | "!" | "′" | "(" | ")" | "[" | "]" | "{" | "}" => 0.04,
        "=" | "≠" | "<" | ">" | "≤" | "≥" | "≈" | "≡" | "∼" | "≃" | "≅" | "∝" | "→" | "←" | "⇒"
        | "⇐" | "↔" | "⇔" | "↦" | "⟹" | "⟺" | "∈" | "∉" | "⊂" | "⊃" | "⊆" | "⊇" => {
            0.24
        }
        "+" | "−" | "-" | "±" | "∓" | "×" | "÷" | "·" | "∘" | "∪" | "∩" | "∧" | "∨" | "⊕" | "⊗" => {
            0.18
        }
        _ => 0.10,
    }
}

pub(super) fn estimate_text_width(text: &str, font_size: f32, style: GlyphStyle) -> f32 {
    let scale = if style.bold { 1.06 } else { 1.0 };
    let mut em = 0.0f32;
    for ch in text.chars() {
        em += if style.monospace {
            0.60
        } else {
            match ch {
                'i' | 'l' | 'j' | 'I' | '1' | '!' | '|' | '.' | ',' | ':' | '∶' | ';' | '′' => {
                    0.34
                }
                'f' | 'r' | 't' | '(' | ')' | '[' | ']' => 0.40,
                'm' | 'w' | 'M' | 'W' | '∞' | '∑' | '∏' | '⟹' | '⟺' => 0.84,
                'A'..='Z' | 'Γ'..='Ω' | 'ℝ' | 'ℕ' | 'ℤ' | 'ℚ' | 'ℂ' => 0.68,
                ' ' => 0.28,
                _ => 0.56,
            }
        };
    }
    em * font_size * scale
}
