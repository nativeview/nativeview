//! Cross-platform vector [`QrCodeView`] rendering [`QrMatrix`] directly through `nv.svg`
//! (`SvgPicture`) on a scannable high-contrast plate.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::Memo;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_svg::SvgValue;
use nativeview_tables::tables::{AriaRole, TextAlign};
use nativeview_view::{
    AriaProps, LeafNode, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp,
    View, component, table_value,
};

use crate::components::qr_code::encoder::{DEFAULT_QR_QUIET_ZONE, QrMatrix};
use crate::components::qr_code::tables::QrErrorCorrection;
use crate::theme::use_theme;

/// Default logical side length (in px) for [`QrCodeView`].
pub const DEFAULT_QR_SIZE_PX: f32 = 192.0;

/// Accessible, pure-vector QR Code primitive backed by `nv.svg` (`SvgPicture`).
///
/// Ideal for 2FA TOTP provisioning URIs (`otpauth://...`) and deep-link device pairing.
/// The QR matrix is memoized once per `(value, ecc)` change and snapped to exact physical module
/// edges when `snap_to_modules` is `true`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn QrCodeView(
    /// Payload text encoded into the QR matrix (UTF-8, URL, `otpauth://...`, etc.).
    value: TextProp,
    /// Error-correction level (`Low`, `Medium`, `Quartile`, `High`; default `Medium`).
    #[prop(default = QrErrorCorrection::Medium)]
    ecc: Prop<QrErrorCorrection>,
    /// Quiet zone width in modules on all four sides (ISO/IEC 18004 minimum is `4`).
    #[prop(default = DEFAULT_QR_QUIET_ZONE)]
    quiet_zone: Prop<usize>,
    /// Target logical pixel side length (default `192.0`).
    #[prop(default = DEFAULT_QR_SIZE_PX)]
    size_px: Prop<f32>,
    /// Device pixel ratio used when snapping modules to physical pixel boundaries (default `1.0`).
    #[prop(default = 1.0f32)]
    dpr: Prop<f32>,
    /// Snap the rendered box to an integer multiple of the symbol grid for crisp module edges.
    #[prop(default = true)]
    snap_to_modules: Prop<bool>,
    /// Override dark module color (defaults to crisp `ColorRgba::BLACK` for camera contrast).
    #[prop(default)]
    dark_color: OptProp<ColorRgba>,
    /// Override quiet-zone plate color (defaults to `ColorRgba::WHITE` for camera contrast).
    #[prop(default)]
    light_color: OptProp<ColorRgba>,
    /// Optional caption displayed below the symbol.
    #[prop(default)]
    caption: OptTextProp,
    /// Fallback notice displayed if `value` exceeds QR version 40 capacity.
    #[prop(default)]
    fallback_text: OptTextProp,
    /// Accessible label (defaults to `"QR code"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides for the outer container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra modifiers attached to the outer container.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let value_copy = value.into_copy();
    let ecc_copy = ecc.into_copy();
    let quiet_copy = quiet_zone.into_copy();
    let size_copy = size_px.into_copy();
    let dpr_copy = dpr.into_copy();
    let snap_copy = snap_to_modules.into_copy();
    let dark_copy = dark_color.into_copy();
    let light_copy = light_color.into_copy();
    let caption_copy = caption.into_copy();
    let fallback_copy = fallback_text.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    // Encode QR matrix ONCE per reactive `(value, ecc)` change and share across branches/layout.
    let matrix_memo: Memo<Option<QrMatrix>> = Memo::new(move || {
        let ecc_val = ecc_copy.get();
        value_copy.with(|v| QrMatrix::encode_text(v.as_ref(), ecc_val).ok())
    });

    let encoded_ok = move || matrix_memo.with(Option::is_some);

    let computed_side = move || {
        let target = size_copy.get();
        let safe_target = if target.is_finite() && target > 0.0 {
            target
        } else {
            DEFAULT_QR_SIZE_PX
        };
        if !snap_copy.get() {
            return safe_target;
        }
        let qz = quiet_copy.get();
        let dpr_val = dpr_copy.get();
        matrix_memo.with(|opt| {
            opt.as_ref().map_or(safe_target, |m| {
                m.snapped_px_for_dpr(safe_target, qz, dpr_val)
            })
        })
    };

    let qr_plate = Show::new(encoded_ok, move || {
        let row = Prop::Derived(Box::new(move || {
            let qz = quiet_copy.get();
            let dark = dark_copy.get().unwrap_or(ColorRgba::BLACK);
            let light = light_copy.get().unwrap_or(ColorRgba::WHITE);
            let picture = matrix_memo.with(|opt| {
                opt.as_ref()
                    .map(|m| m.to_svg_picture_with_colors(qz, dark, light))
            });
            SvgValue {
                picture,
                tint: Some(Rgba::from(dark)),
                mirror_directional: false,
            }
        }));
        let label = OptTextProp::Derived(Box::new(move || {
            Some(aria_label_copy.get().unwrap_or(Cow::Borrowed("QR code")))
        }));
        Node::new()
            .data_slot("qr-code-plate")
            .aria(AriaProps::new().role(AriaRole::Image).label(label))
            .style(move || {
                let theme = use_theme();
                let plate_bg = light_copy.get().unwrap_or(ColorRgba::WHITE);
                TypedStyle::new()
                    .bg(plate_bg)
                    .radius(theme.radius.md)
                    .border(1.0, theme.border.subtle)
                    .overflow_clip()
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
            })
            .child(
                LeafNode::new()
                    .data_slot("qr-code-svg")
                    .with(table_value::<SvgValue, _>(row))
                    .style(move || {
                        let side = computed_side();
                        TypedStyle::new()
                            .width_px(side)
                            .min_width_px(side)
                            .min_height_px(side)
                            .aspect_ratio(1.0)
                            .flex_shrink(0.0)
                    }),
            )
    });

    let fallback_notice = Show::new(
        move || !encoded_ok(),
        move || {
            Node::new()
                .data_slot("qr-code-fallback")
                .aria(AriaProps::new().role(AriaRole::Status))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.subtle)
                        .radius(theme.radius.md)
                        .padding(theme.spacing.md)
                })
                .child(
                    Text(move || {
                        fallback_copy
                            .get()
                            .unwrap_or(Cow::Borrowed("Payload exceeds QR code capacity."))
                    })
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.label.size)
                            .color(theme.text.secondary)
                            .text_align(TextAlign::Center)
                    }),
                )
        },
    );

    let caption_view = Show::new(
        move || caption_copy.get().is_some_and(|c| !c.is_empty()),
        move || {
            Node::new().data_slot("qr-code-caption").child(
                Text(move || caption_copy.get().unwrap_or(Cow::Borrowed(""))).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .color(theme.text.secondary)
                        .text_align(TextAlign::Center)
                }),
            )
        },
    );

    Node::new()
        .test_id(test_id)
        .data_slot("qr-code")
        .style(move || {
            let theme = use_theme();
            let base = TypedStyle::new()
                .flex_col()
                .align_items(FlexAlign::Center)
                .gap(theme.spacing.xs);
            base.merge_opt(nv_style_copy.get().as_ref())
        })
        .with(with)
        .child(qr_plate)
        .child(fallback_notice)
        .child(caption_view)
}
