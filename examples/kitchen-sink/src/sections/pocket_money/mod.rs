//! End-to-end Pocket Money app showcase composing all 10 shipped engine & UI primitives:
//! 1. OpenType tabular figures & superscripts (`£` and `.50`)
//! 2. Rolling-number `TransitionText`
//! 2a. `hit-outset` tap targets + reachable `HoverCard`
//! 2b. `Hero` shared-element zoom transition (Jar Card -> Jar Detail)
//! 2c. Liquid Glass (`GlassEffectContainer`, `ToolbarVariant::Glass`, `SheetVariant::Glass`,
//!     `ButtonVariant::Glass`, `RotaryDialVariant::Glass`)
//! 3. Edge-anchored `Sheet` with `SheetPresenter` scale/corner-rounding/dim/blur
//! 4. Real hardware `use_display_cutout()` + `IslandToastViewport`
//! 5. 3D transforms (`perspective`, `preserve-3d`, `rotate_y`, `backface-hidden`)
//! 6. Native scroll snapping (`snap-x snap-mandatory snap-center`, `on_scroll_snap`)
//! 7. Angular drag tactile `RotaryDial`
//! 8. `ParticleEmitter` celebration confetti / coin bursts (`PointerEvents::None`)
//! 9. `LottieView` vector badges & trim-checkmark completion feedback.

mod chores;
mod deposit_sheet;
mod header;
mod jars;
mod model;

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_particles::{EmissionMode, ParticleEmitter, ParticleSpec};
use nativeview_reactive::Callback;
use nativeview_router::{Outlet, RetentionPolicy, RouterProvider};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{FlexWrap, Overflow, PointerEvents};
use nativeview_ui::{
    use_toast, Button, ButtonSize, ButtonVariant, ChromeMaterial, GlassEffectContainer,
    IslandToastViewport, PresenterEffectConfig, ThemeProvider, ToastProvider, ToastSurface,
    Toolbar, ToolbarVariant,
};
use nativeview_view::{component, view, AnyView, Node, TraitValueScope, View};

use crate::shell::AppHandle;

use chores::ChoresChecklist;
use deposit_sheet::AddMoneySheet;
use header::PocketMoneyHeader;
use jars::{JarDetailView, PocketMoneyRoute, SavingsJarsCarousel};
use model::{CelebrationPreset, PocketMoneyStore};

#[component]
pub fn PocketMoneySection(handle: AppHandle) -> impl View {
    let store = PocketMoneyStore::new();

    let effective_reduced = move || {
        use_trait::<ReducedMotion>()
            || handle.with_state(|st| st.reduced_motion)
            || store.local_reduced_motion.get()
    };

    TraitValueScope::<ReducedMotion, _>::new(
        effective_reduced,
        ToastProvider::builder()
            .max_visible(4)
            .render_viewport(false)
            .children(AnyView::new(
                PocketMoneyBody::builder()
                    .handle(handle)
                    .store(store)
                    .build(),
            ))
            .build(),
    )
}

#[component]
fn PocketMoneyBody(handle: AppHandle, store: PocketMoneyStore) -> impl View {
    let toast = use_toast();

    let open_deposit_for = Callback::new(move |jar_idx: usize| {
        store.dial_jar.set(jar_idx);
        store.active_jar.set(jar_idx);
        handle
            .presenter_effect
            .set(PresenterEffectConfig::blurred(8.0));
        store.sheet_open.set(true);
    });

    let open_deposit_active = Callback::new(move |()| {
        let jar_idx = store.active_jar.peek();
        open_deposit_for.call(jar_idx);
    });

    let restore_presenter = Callback::new(move |()| {
        handle.presenter_effect.set(PresenterEffectConfig::CARD);
    });

    let router = RouterProvider::new(PocketMoneyRoute::Home, move |route: &PocketMoneyRoute| {
        match *route {
            PocketMoneyRoute::Home => AnyView::new(view! {
                Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(18.0)) {
                    SavingsJarsCarousel(store: store)
                    ChoresChecklist(store: store)
                }
            }),
            PocketMoneyRoute::JarDetail { id } => AnyView::new(view! {
                JarDetailView(
                    id: id,
                    store: store,
                    on_open_deposit: open_deposit_for,
                )
            }),
        }
    })
    .retention(RetentionPolicy::KeepStack { max_alive: 4 })
    .child(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col())
            .child(Outlet),
    );

    let toast_celebrate = toast.clone();

    view! {
        Node(
            test_id: "section-pocket-money",
            style: TypedStyle::new()
                .width_pct(100.0)
                .position_relative()
                .flex_col()
                .gap(18.0)
                .padding_bottom(12.0),
        ) {
            PocketMoneyHeader(
                store: store,
                on_open_deposit: open_deposit_active,
            )

            Node(style: TypedStyle::new().width_pct(100.0).flex_col()) {
                {router}
            }

            // Floating Liquid Glass bottom action bar over a vibrant refraction strip
            Node(
                test_id: "pm-glass-dock-backdrop",
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .padding_xy(16.0, 14.0)
                    .radius(24.0)
                    .overflow(Overflow::Clip)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .linear_gradient(
                        120.0,
                        [
                            GradientStop::new(0.0, ColorRgba::rgb(79, 70, 229)),
                            GradientStop::new(0.5, ColorRgba::rgb(217, 70, 239)),
                            GradientStop::new(1.0, ColorRgba::rgb(14, 165, 233)),
                        ],
                    ),
            ) {
                ThemeProvider(
                    theme: move || {
                        nativeview_ui::use_theme().with_chrome_material(ChromeMaterial::Glass)
                    },
                ) {
                    GlassEffectContainer(spacing: 16.0, merge_group: 42u32) {
                        Toolbar(
                            test_id: "pm-glass-toolbar",
                            variant: ToolbarVariant::Glass,
                            accessibility_label: "Pocket money actions",
                            nv_style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .padding_xy(10.0, 8.0)
                                .gap(10.0)
                                .radius(999.0),
                        ) {
                            Button(
                                id: "pm-action-add-money",
                                test_id: "pm-action-add-money",
                                variant: ButtonVariant::Glass,
                                size: ButtonSize::Sm,
                                on_press: move |()| open_deposit_active.call(()),
                            ) {
                                Text("Add Money")
                            }
                            Button(
                                test_id: "pm-action-chores",
                                variant: ButtonVariant::Glass,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    store.chores_highlighted.with_mut(|v| *v = !*v);
                                },
                            ) {
                                Text(move || {
                                    let done = store
                                        .chores_done
                                        .with(|a| a.iter().filter(|&&v| v).count());
                                    format!("Chores ({done}/3)")
                                })
                            }
                            Button(
                                test_id: "pm-action-celebrate",
                                variant: ButtonVariant::Glass,
                                size: ButtonSize::Sm,
                                on_press: move |()| store.celebrate(&toast_celebrate),
                            ) {
                                Text("Celebrate")
                            }
                        }
                    }
                }
            }

            // Liquid Glass bottom sheet + RotaryDial
            AddMoneySheet(
                store: store,
                on_closed: restore_presenter,
            )

            // Full-stage pass-through celebration confetti & coin bursts
            ParticleEmitter(
                test_id: Some("pm-confetti-emitter"),
                spec: move || {
                    let base = match store.confetti_preset.get() {
                        CelebrationPreset::Confetti => ParticleSpec::confetti(),
                        CelebrationPreset::Coins => ParticleSpec::coin_burst(),
                    };
                    base.mode(EmissionMode::Burst)
                        .reduced_motion(use_trait::<ReducedMotion>())
                        .clip_to_bounds(true)
                },
                burst_seq: move || store.confetti_seq.get(),
                hit_test: PointerEvents::None,
                style: Some(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top(Dimension::Points(0.0))
                        .inset_right(Dimension::Points(0.0))
                        .inset_bottom(Dimension::Points(0.0))
                        .inset_left(Dimension::Points(0.0))
                        .z_index(50),
                ),
            )

            // Cutout-anchored Island Toast viewport
            IslandToastViewport(
                test_id: "pm-island-toast-viewport",
                surface: ToastSurface::Auto,
            )
        }
    }
}
