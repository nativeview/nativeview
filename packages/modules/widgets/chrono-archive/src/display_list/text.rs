//! Platform font attachment and styled text encoders (`CodablePlatformFont`, `DlText`)
//! for iOS 27 `DisplayList`.

use crate::proto::ProtoWriter;

use super::paint::{write_cg_float, ColorHdr, Rect, Vec2};

/// Encodes a `CodablePlatformFont` Protobuf chunk for attachment in the archive.
pub fn encode_platform_font_chunk(
    font_size: f32,
    font_weight: u16,
    monospace: bool,
    italic: bool,
) -> Vec<u8> {
    let mut w = ProtoWriter::with_capacity(48);
    // System text style base ("UICTFontTextStyleBody") + explicit point size + CoreText traits.
    w.write_str(5, "UICTFontTextStyleBody");
    w.write_varint(6, 3); // Large (standard) content size category
    write_cg_float(&mut w, 7, font_size.clamp(6.0, 200.0), false);
    let ct_weight = css_weight_to_coretext(font_weight);
    let symbolic: u64 = (if font_weight >= 600 { 2 } else { 0 }) | (if italic { 1 } else { 0 });
    w.write_message(8, |t| {
        if symbolic != 0 {
            t.write_varint(1, symbolic);
        }
        t.write_f32(2, ct_weight);
        if monospace {
            t.write_str(5, "NSCTFontUIFontDesignMonospaced");
        }
    });
    w.write_varint(16, 0); // textStylePlatform = iOS
    w.into_bytes()
}

fn css_weight_to_coretext(weight: u16) -> f32 {
    match weight {
        0..=150 => -0.8,
        151..=250 => -0.6,
        251..=350 => -0.4,
        351..=450 => 0.0,
        451..=550 => 0.23,
        551..=650 => 0.30,
        651..=750 => 0.40,
        751..=850 => 0.56,
        _ => 0.62,
    }
}

/// Text alignment mapping onto `NSParagraphStyle` & `TextLayoutProperties`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DlTextAlign {
    #[default]
    Leading,
    Center,
    Trailing,
}

/// Styled text content (`DisplayList.Content.Value` tag 4).
#[derive(Debug, Clone)]
pub struct DlText {
    pub text: String,
    pub font_chunk_index: u32,
    pub color: ColorHdr,
    pub align: DlTextAlign,
    pub line_limit: Option<u64>,
    pub line_spacing: f32,
    pub tracking: f32,
    pub size: Vec2,
}

impl DlText {
    pub fn encode(&self, w: &mut ProtoWriter) {
        let utf16_len = self.text.encode_utf16().count() as u64;
        w.write_message(1, |st| {
            // f1: CodableAttributedString
            st.write_message(1, |attr| {
                attr.write_str(1, &self.text);
                if utf16_len > 0 {
                    attr.write_message(2, |rng| {
                        rng.write_varint(2, utf16_len);
                        rng.write_message(3, |font_ref| {
                            font_ref.write_varint(1, u64::from(self.font_chunk_index));
                        });
                        rng.write_message(4, |c| self.color.encode(c));
                        rng.write_message(5, |ps| {
                            // iOS `UIKit/NSText.h`: Left = 0, Center = 1, Right = 2.
                            let ns_align = match self.align {
                                DlTextAlign::Leading => 0,
                                DlTextAlign::Center => 1,
                                DlTextAlign::Trailing => 2,
                            };
                            if ns_align != 0 {
                                ps.write_varint(1, ns_align);
                            }
                            if self.line_spacing > 0.0 {
                                write_cg_float(ps, 4, self.line_spacing, true);
                            }
                        });
                        if self.tracking != 0.0 {
                            write_cg_float(rng, 9, self.tracking, true);
                        }
                    });
                }
            });
            // f2: layout bounds CGRect
            st.write_message(2, |r| Rect::size_only(self.size.x, self.size.y).encode(r));
            // f5: TextLayoutProperties
            st.write_message(5, |lp| {
                if let Some(limit) = self.line_limit {
                    lp.write_varint(2, limit);
                }
                if self.line_spacing > 0.0 {
                    write_cg_float(lp, 5, self.line_spacing, true);
                }
                let ml_align = match self.align {
                    DlTextAlign::Leading => 1,
                    DlTextAlign::Center => 2,
                    DlTextAlign::Trailing => 3,
                };
                if ml_align != 1 {
                    lp.write_varint(12, ml_align);
                }
            });
        });
        w.write_message(2, |s| self.size.encode(s));
    }
}
