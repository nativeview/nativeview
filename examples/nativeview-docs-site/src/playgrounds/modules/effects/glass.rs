//! `module-glass`: the toolbar of a photo viewer, floating over the photo.

use nativeview_docs::{DemoPanel, demo_choice};
use nativeview_ui::GlassVariant;

use crate::playgrounds::modules::media::media_url;
use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;
use nativeview_ui::{
    GlassSpec, Icon, IconButton, IconSource, Image, ImageSrc, ViewBox, glass_modifier,
};
use nativeview_view::{ModifierList, Prop, View, component, view};

const MINUS: SvgPicture = svg_picture!("assets/media/minus.svg");
const PLUS: SvgPicture = svg_picture!("assets/media/plus.svg");
const HEART: SvgPicture = svg_picture!("assets/media/heart.svg");
const HEART_FILLED: SvgPicture = svg_picture!("assets/media/heart-filled.svg");

/// A round button made of glass.
#[component]
fn GlassButton(
    label: &'static str,
    icon: Prop<IconSource>,
    glass: LocalSignal<GlassSpec>,
    #[prop(default = false)] disabled: Prop<bool>,
    test_id: &'static str,
    #[prop(into)] on_press: Callback<()>,
) -> impl View {
    view! {
        IconButton(
            accessibility_label: label,
            test_id: test_id,
            disabled: disabled,
            on_press: on_press,
            with: ModifierList::new().with(glass_modifier(move || Some(glass.get().interactive(true)))),
            nv_style: TypedStyle::new().width_px(52.0).height_px(52.0).radius(26.0),
        ) {
            Icon(icon: icon, tint: ColorRgba::WHITE)
        }
    }
}

/// A photo with zoom and favorite buttons. `zoom` counts steps from 0 (the whole photo) to 3.
#[component]
pub fn PhotoViewer(
    photo: String,
    glass: LocalSignal<GlassSpec>,
    #[prop(default = 32.0)] merge_spacing: Prop<f32>,
) -> impl View {
    let zoom = LocalSignal::new(0u8);
    let favorite = LocalSignal::new(false);
    let merge_spacing = merge_spacing.into_copy();
    let visible_part = move || {
        let size = 1.0 - f32::from(zoom.get()) * 0.2;
        ViewBox::new((1.0 - size) * 0.66, (1.0 - size) * 0.43, size, size)
    };

    view! {
        Node(
            style: TypedStyle::col()
                .position_relative()
                .width_pct(100.0)
                .height_px(300.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::FlexEnd)
                .padding(24.0)
                .radius(12.0)
                .overflow_clip(),
        ) {
            Image(
                src: ImageSrc::Url(photo),
                alt: "A lake between mountains at sunset",
                view_box: visible_part,
                nv_style: TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_left_px(0.0)
                    .width_pct(100.0)
                    .height_pct(100.0),
            )
            Node(
                style: TypedStyle::row().position_relative().gap(6.0),
                with: glass_modifier(move || Some(GlassSpec::container(merge_spacing.get()))),
            ) {
                GlassButton(
                    label: "Zoom out",
                    test_id: "glass-zoom-out",
                    icon: IconSource::from(MINUS),
                    glass: glass,
                    disabled: move || zoom.get() == 0,
                    on_press: move |()| zoom.set(zoom.peek().saturating_sub(1)),
                )
                GlassButton(
                    label: "Favorite",
                    test_id: "glass-favorite",
                    icon: move || IconSource::from(if favorite.get() { HEART_FILLED } else { HEART }),
                    glass: glass,
                    on_press: move |()| favorite.set(!favorite.peek()),
                )
                GlassButton(
                    label: "Zoom in",
                    test_id: "glass-zoom-in",
                    icon: IconSource::from(PLUS),
                    glass: glass,
                    disabled: move || zoom.get() == 3,
                    on_press: move |()| zoom.set((zoom.peek() + 1).min(3)),
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("glass.rs"), "demo")
}

#[component]
pub fn ModuleGlassDemo() -> impl View {
    const VARIANTS: [(GlassVariant, &str, &str); 3] = [
        (GlassVariant::Regular, "regular", "Regular"),
        (GlassVariant::Clear, "clear", "Clear"),
        (GlassVariant::Tinted, "tinted", "Tinted"),
    ];
    const MERGE: [(bool, &str, &str); 2] = [(true, "fluid", "Fluid"), (false, "sharp", "Sharp")];
    let glass = LocalSignal::new(GlassSpec::regular());
    let merged = LocalSignal::new(true);
    let accent = nativeview_ui::accent_indicator(&nativeview_ui::use_theme());
    let choose = move |variant| {
        glass.set(match variant {
            GlassVariant::Tinted => GlassSpec::tinted(accent.with_alpha(110)),
            GlassVariant::Clear => GlassSpec::clear(),
            _ => GlassSpec::regular(),
        });
    };
    DemoPanel::new("pg-mod-glass-root")
        .control(demo_choice("pg-mod-glass-variant", "Glass variant", &VARIANTS, move || glass.get().variant, choose))
        .control(demo_choice("pg-mod-glass-merge", "Merge", &MERGE, move || merged.get(), move |v| merged.set(v)))
        .demo(view! {
            PhotoViewer(
                photo: media_url("lake.jpg"),
                glass: glass,
                merge_spacing: move || if merged.get() { 32.0 } else { 0.0 },
            )
        })
        .fill()
        .build()
}
