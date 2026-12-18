//! Motion section card demonstrating `Hero` shared-element and native zoom transitions:
//! default platform-native zoom on iOS 18+ (UIKit/SwiftUI), Android (Views/Compose + predictive
//! back), and Web cross-document View Transitions, with an interactive toggle to compare against
//! `.cross_platform()` spring FLIP flights.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_router::{
    define_routes, use_router, Hero, HeroTransitionMode, Outlet, RetentionPolicy, RouterProvider,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_tables::FlexWrap;
use nativeview_ui::{use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AnyView, AriaProps, Node, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

define_routes! {
    enum HeroGalleryRoute {
        #[route("/")]
        Grid,
        #[route("/item/:id")]
        Detail { id: u8 },
    }
}

struct GalleryItem {
    id: u8,
    tag: &'static str,
    title: &'static str,
    subtitle: &'static str,
    details: &'static str,
    color: ColorRgba,
}

const ITEMS: [GalleryItem; 3] = [
    GalleryItem {
        id: 0,
        tag: "ks-hero-alpine",
        title: "Alpine Dawn",
        subtitle: "2,480 m · Dolomites",
        details: "Hero uses native iOS 18+ zoom transitions, Android shared-element + predictive-back scrubbing, and Web SSR view-transition-name by default.",
        color: ColorRgba::rgb(44, 107, 179),
    },
    GalleryItem {
        id: 1,
        tag: "ks-hero-coastal",
        title: "Coastal Fog",
        subtitle: "Pacific Headlands",
        details: "Call .cross_platform() on Hero to opt out of platform-native zoom and run the engine spring FLIP flight everywhere.",
        color: ColorRgba::rgb(28, 128, 114),
    },
    GalleryItem {
        id: 2,
        tag: "ks-hero-desert",
        title: "Desert Dusk",
        subtitle: "Red Rock Basin",
        details: "Swipe back interactively on iOS 18+ or Android 14+ (or press Back) to return smoothly to the source thumbnail.",
        color: ColorRgba::rgb(189, 91, 49),
    },
];

fn item_by_id(id: u8) -> &'static GalleryItem {
    ITEMS.get(usize::from(id)).unwrap_or(&ITEMS[0])
}

#[component]
pub fn HeroZoomCard(handle: AppHandle) -> impl View {
    let use_native = LocalSignal::new(true);
    let pseudo = move || handle.read_state().pseudo_locale;

    let router = RouterProvider::new(HeroGalleryRoute::Grid, move |route: &HeroGalleryRoute| {
        let mode = if use_native.get() {
            HeroTransitionMode::Native
        } else {
            HeroTransitionMode::CrossPlatform
        };
        match *route {
            HeroGalleryRoute::Grid => AnyView::new(HeroGridView::builder().mode(mode).build()),
            HeroGalleryRoute::Detail { id } => {
                AnyView::new(HeroDetailView::builder().id(id).mode(mode).build())
            }
        }
    })
    .retention(RetentionPolicy::KeepStack { max_alive: 4 })
    .child(
        Node::new()
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_height_px(210.0)
                    .flex_col(),
            )
            .child(Outlet),
    );

    view! {
        DemoStage(
            test_id: "ks-hero-zoom-card",
            title: move || Some(copy("Hero & Native Zoom Transitions", pseudo())),
            description: move || Some(copy(
                "Tap any card to zoom into its detail route. Default mode uses native iOS 18+ zoom, Android shared-element + predictive back, and Web View Transitions.",
                pseudo(),
            )),
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Node(style: TypedStyle::new().flex_row().gap(6.0)) {
                    Button(
                        test_id: "ks-hero-mode-native",
                        variant: move || {
                            if use_native.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| use_native.set(true),
                    ) {
                        Text("Default (Native)")
                    }
                    Button(
                        test_id: "ks-hero-mode-cross-platform",
                        variant: move || {
                            if !use_native.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| use_native.set(false),
                    ) {
                        Text(".cross_platform()")
                    }
                }
                Badge(
                    label: move || {
                        if use_native.get() {
                            "HeroTransitionMode::Native".to_owned()
                        } else {
                            "HeroTransitionMode::CrossPlatform".to_owned()
                        }
                    },
                    variant: move || {
                        if use_native.get() {
                            BadgeVariant::Accent
                        } else {
                            BadgeVariant::Neutral
                        }
                    },
                )
            }
            {router}
        }
    }
}

#[component]
fn HeroGridView(mode: HeroTransitionMode) -> impl View {
    let nav = use_router::<HeroGalleryRoute>();
    let cards: Vec<AnyView> = ITEMS
        .iter()
        .map(|item| {
            let nav_card = nav;
            let id = item.id;
            let swatch = view! {
                Node(
                    test_id: format!("ks-hero-thumb-{id}"),
                    aria: AriaProps::new().role(AriaRole::Button).label(item.title),
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(88.0)
                        .radius(10.0)
                        .bg(item.color)
                        .padding(12.0)
                        .flex_col()
                        .justify_content(FlexJustify::FlexEnd),
                    on_press: move |_| {
                        let _ = nav_card.push(HeroGalleryRoute::Detail { id });
                    },
                ) {
                    Text(
                        item.title,
                        style: TypedStyle::new()
                            .font_size(14.0)
                            .font_weight(600)
                            .color(ColorRgba::WHITE),
                    )
                }
            };
            let hero = Hero::new(item.tag, swatch).transition_mode(mode);
            AnyView::new(view! {
                Node(
                    test_id: format!("ks-hero-card-{id}"),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_basis_px(130.0)
                            .min_width_px(120.0)
                            .flex_col()
                            .gap(6.0)
                            .padding(8.0)
                            .radius(12.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.subtle)
                    },
                ) {
                    {hero}
                    Text(
                        item.subtitle,
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .line_height_ratio(theme.typography.caption.line_height)
                                .color(theme.text.secondary)
                        },
                    )
                }
            })
        })
        .collect();

    view! {
        Node(
            test_id: "ks-hero-grid",
            style: TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .gap(10.0),
        ) {
            {cards}
        }
    }
}

#[component]
fn HeroDetailView(id: u8, mode: HeroTransitionMode) -> impl View {
    let nav = use_router::<HeroGalleryRoute>();
    let item = item_by_id(id);
    let banner = view! {
        Node(
            test_id: format!("ks-hero-detail-banner-{id}"),
            style: TypedStyle::new()
                .width_pct(100.0)
                .height_px(136.0)
                .radius(14.0)
                .bg(item.color)
                .padding(16.0)
                .flex_col()
                .justify_content(FlexJustify::FlexEnd)
                .gap(4.0),
        ) {
            Text(
                item.title,
                style: TypedStyle::new()
                    .font_size(22.0)
                    .font_weight(700)
                    .color(ColorRgba::WHITE),
            )
            Text(
                item.subtitle,
                style: TypedStyle::new()
                    .font_size(13.0)
                    .color(ColorRgba::rgba(255, 255, 255, 220)),
            )
        }
    };
    let hero = Hero::new(item.tag, banner).transition_mode(mode);

    view! {
        Node(
            test_id: "ks-hero-detail",
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(12.0)
                    .padding(16.0)
                    .radius(14.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.subtle)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Button(
                    test_id: "ks-hero-back",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let _ = nav.pop();
                    },
                ) {
                    Text("Back to Gallery")
                }
                Badge(label: item.tag, variant: BadgeVariant::Neutral)
            }
            {hero}
            Text(
                item.details,
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .color(theme.text.secondary)
                },
            )
        }
    }
}
