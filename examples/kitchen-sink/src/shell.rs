//! Top-level responsive `KitchenSinkApp` shell: toolbar, search filter, sidebar/mobile nav,
//! `ThemeProvider`, `FocusScopeProvider`, `ToastProvider`, and synced `KitchenSinkState` store.

use nativeview_abi::{
    Dimension, EdgeInsets, FlexAlign, FlexJustify, METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW,
};
use nativeview_host_services::HostServiceProvider;
use nativeview_interop::traits::{use_trait, SafeAreaInsets, TextScale, TraitOverrides};
use nativeview_reactive::{
    create_effect, provide_context_in_scope, untrack, LocalSignal, Memo, ScopeId, StoredValue,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow, Scroll};
use nativeview_tables::{MediaQuery, RowPatch, StylePatchExt};
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, FocusScopeProvider,
    Separator, ShortcutProvider, ThemeProvider, ToastProvider,
};
use nativeview_view::{component, table_effect, view, AriaProps, ScrollProps, TraitScope, View};

use crate::i18n_copy::copy;
use crate::sections;
use crate::sidebar::SidebarNavItem;
use crate::state::{
    take_or_default_host_services, take_or_default_store, GallerySection, KitchenSinkState,
    SharedHostServices, SharedKitchenSinkStore,
};
use crate::toolbar::KitchenSinkToolbar;

/// Shared reactive state handle passed to section components so every mutation updates both
/// the live reactive signal and the `KitchenSinkModule` persistence store synchronously.
#[derive(Clone, Copy)]
pub struct AppHandle {
    pub state: LocalSignal<KitchenSinkState>,
    store: StoredValue<SharedKitchenSinkStore>,
    host: StoredValue<SharedHostServices>,
}

impl AppHandle {
    pub fn read_state(self) -> KitchenSinkState {
        self.state.get()
    }

    pub fn peek_state(self) -> KitchenSinkState {
        self.state.peek()
    }

    pub fn with_state<R>(self, f: impl FnOnce(&KitchenSinkState) -> R) -> R {
        self.state.with(f)
    }

    pub fn update(self, f: impl FnOnce(&mut KitchenSinkState)) {
        let next = self.state.with_mut(|st| {
            f(st);
            st.clone()
        });
        self.store.with(|store| {
            if let Ok(mut guard) = store.lock() {
                *guard = next;
            }
        });
    }

    pub fn toggle_inspector(self) {
        self.host.with(|host| {
            let _ = host.invoke_sync(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[]);
        });
    }
}

/// Root interactive Kitchen Sink gallery component.
#[component]
pub fn KitchenSinkApp() -> impl View {
    let shared_store = take_or_default_store();
    let shared_host = take_or_default_host_services();
    let initial_state = shared_store
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let state = LocalSignal::new(initial_state);
    // Root context: the module updates host environment (OS appearance) in place through it.
    provide_context_in_scope(ScopeId::ROOT, state);
    let handle = AppHandle {
        state,
        store: StoredValue::new(shared_store),
        host: StoredValue::new(shared_host),
    };

    let theme_fn = move || state.with(KitchenSinkState::build_theme);
    let scale_overrides_fn = move || {
        state.with(|st| {
            st.text_scale_override
                .map_or_else(TraitOverrides::new, |p| {
                    TraitOverrides::single::<TextScale>(p.scale())
                })
        })
    };

    TraitScope::new(
        scale_overrides_fn,
        view! {
            FocusScopeProvider {
                ThemeProvider(theme: theme_fn) {
                    ShortcutProvider {
                        ToastProvider(max_visible: 5, render_viewport: true) {
                            KitchenSinkShell(handle: handle)
                        }
                    }
                }
            }
        },
    )
}

#[component]
fn KitchenSinkShell(handle: AppHandle) -> impl View {
    let search_query = LocalSignal::new(String::new());
    let pseudo_memo = Memo::new(move || handle.with_state(|st| st.pseudo_locale));
    let active_section = Memo::new(move || handle.with_state(|st| st.active_section));
    let scroll_reset_seq = LocalSignal::new(0u32);
    let bump_scroll_reset = move || {
        let next = scroll_reset_seq.peek().wrapping_add(1);
        scroll_reset_seq.set(if next == 0 { 1 } else { next });
    };
    let search_active = Memo::new(move || search_query.with(|q| !q.trim().is_empty()));
    let last_scroll_key =
        LocalSignal::new(untrack(|| (active_section.get(), search_active.get())));
    create_effect(move || {
        let key = (active_section.get(), search_active.get());
        if last_scroll_key.peek() != key {
            last_scroll_key.set(key);
            bump_scroll_reset();
        }
    });
    let select_section = move |sec: GallerySection| {
        let same_unfiltered = !search_active.peek() && active_section.peek() == sec;
        search_query.set(String::new());
        handle.update(|st| st.active_section = sec);
        if same_unfiltered {
            bump_scroll_reset();
        }
    };
    let reset_scroll_mod = move || {
        table_effect(
            move || scroll_reset_seq.get(),
            |tx, node, &seq| {
                if seq != 0 {
                    tx.edit::<Scroll>(node)
                        .requested_scroll_y(Some(0.0))
                        .requested_scroll_seq(seq);
                }
            },
        )
    };

    let matching_sections = Memo::new(move || {
        let query_owned = search_query.get();
        let query = query_owned.trim();
        let contains_ci = |haystack: &str, needle: &str| -> bool {
            haystack
                .as_bytes()
                .windows(needle.len())
                .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
        };
        if query.is_empty() {
            vec![active_section.get()]
        } else {
            GallerySection::ALL
                .into_iter()
                .filter(|sec| contains_ci(sec.label(), query) || contains_ci(sec.keywords(), query))
                .collect()
        }
    });

    let main_pad_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(1080.0)
        .flex_col()
        .padding(20.0)
        // Reserve clearance below the final card so bottom actions always scroll above the fixed
        // `ToastViewport` (`bottom: 16px`).
        .padding_bottom(104.0)
        .gap(18.0)
        .at(
            MediaQuery::max_width(639),
            RowPatch::new()
                .padding_insets(EdgeInsets {
                    top: 12.0,
                    right: 12.0,
                    bottom: 104.0,
                    left: 12.0,
                })
                .gap(14.0),
        );

    view! {
        Node(
            test_id: "kitchen-sink-root",
            with: ScrollProps::new(),
            with: reset_scroll_mod(),
            style: move || {
                let theme = use_theme();
                let large_text = theme.text_scale >= 1.5;
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .flex_col()
                    .bg(theme.surface.base)
                    .color_scheme(theme.scheme())
                    .overflow_x(Overflow::Hidden)
                    .overflow_y(if large_text { Overflow::Auto } else { Overflow::Hidden })
                    .at(
                        MediaQuery::max_width(899),
                        RowPatch::new().overflow_y(Overflow::Auto),
                    )
            },
        ) {
            KitchenSinkToolbar(
                handle: handle,
                search_query: search_query,
                pseudo_memo: pseudo_memo,
            )

            Separator(margin: 0.0)

            // Mobile compact section pill strip (< 900px)
            Node(
                test_id: "ks-mobile-nav",
                show_on: MediaQuery::max_width(899),
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0)
                        .padding_xy(12.0, 10.0)
                        .bg(theme.surface.raised)
                        .flex_shrink(0.0)
                },
            ) {
                for sec in GallerySection::ALL {
                    Button(
                        test_id: format!("ks-mobile-tab-{}", sec.id()),
                        variant: move || {
                            let empty_q = search_query.with(|q| q.trim().is_empty());
                            if empty_q && active_section.get() == sec {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| select_section(sec),
                    ) {
                        Text(move || copy(sec.short_label(), pseudo_memo.get()))
                    }
                }
            }

            // Responsive Body: Desktop Sidebar + Scrollable Gallery Content
            Node(
                style: move || {
                    let theme = use_theme();
                    let large_text = theme.text_scale >= 1.5;
                    let safe = use_trait::<SafeAreaInsets>();
                    let body_insets = EdgeInsets {
                        top: 0.0,
                        right: safe.right,
                        bottom: safe.bottom,
                        left: safe.left,
                    };
                    (if large_text {
                        TypedStyle::new()
                            .flex_row()
                            .width_pct(100.0)
                            .flex_shrink(0.0)
                            .at(MediaQuery::max_width(899), RowPatch::new().flex_col())
                    } else {
                        TypedStyle::new()
                            .flex_row()
                            .width_pct(100.0)
                            .flex_grow(1.0)
                            .min_height_px(0.0)
                            .at(
                                MediaQuery::max_width(899),
                                RowPatch::new()
                                    .flex_col()
                                    .flex_grow(0.0)
                                    .flex_shrink(0.0),
                            )
                    })
                    .padding_insets(body_insets)
                },
            ) {
                // Desktop left navigation sidebar (>= 900px)
                Node(
                    test_id: "ks-desktop-sidebar",
                    with: sections::tv_focus_group("ks-sidebar"),
                    show_on: MediaQuery::min_width(900),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_px(theme.scaled_control_px(276.0).min(320.0))
                            .flex_shrink(0.0)
                            .flex_col()
                            .justify_content(FlexJustify::SpaceBetween)
                            .padding(14.0)
                            .gap(12.0)
                            .bg(theme.surface.raised)
                            .border(1.0, theme.border.default)
                            .overflow_mode(Overflow::Auto)
                    },
                ) {
                    Node(
                        aria: AriaProps::new()
                            .role(AriaRole::Navigation)
                            .label("Gallery sections"),
                        style: TypedStyle::new().flex_col().gap(6.0).width_pct(100.0),
                    ) {
                        Text(
                            move || copy("SECTIONS", pseudo_memo.get()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .line_height_ratio(theme.typography.caption.line_height)
                                    .font_weight(700)
                                    .color(theme.text.tertiary)
                                    .padding_xy(8.0, 4.0)
                            },
                        )
                        for sec in GallerySection::ALL {
                            SidebarNavItem(
                                section: sec,
                                active: move || {
                                    search_query.with(|q| q.trim().is_empty())
                                        && active_section.get() == sec
                                },
                                pseudo: pseudo_memo,
                                on_select: move |()| select_section(sec),
                            )
                        }
                    }

                    // Live State Snapshot Summary
                    Node(
                        test_id: "ks-sidebar-summary",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_col()
                                .gap(6.0)
                                .padding(12.0)
                                .radius(10.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        },
                    ) {
                        Text(
                            move || copy("LIVE SESSION STATE", pseudo_memo.get()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .line_height_ratio(theme.typography.caption.line_height)
                                    .font_weight(700)
                                    .color(theme.text.tertiary)
                            },
                        )
                        Text(
                            move || {
                                handle.with_state(|st| {
                                    format!(
                                        "Theme: {} · {}",
                                        st.theme_mode.label(),
                                        crate::state::density_label(st.density)
                                    )
                                })
                            },
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            move || {
                                let scale_pct = (use_theme().text_scale * 100.0).round() as u32;
                                handle.with_state(|st| {
                                    format!(
                                        "Locale: {} · Text: {scale_pct}% · Count: {}",
                                        st.locale.tag(),
                                        st.counter
                                    )
                                })
                            },
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.tertiary)
                            },
                        )
                        Badge(
                            label: "Binary Snapshot Ready",
                            variant: BadgeVariant::Success,
                        )
                    }
                }

                // Main scrollable showcase surface
                Node(
                    test_id: "ks-main-scroll",
                    with: ScrollProps::new(),
                    with: reset_scroll_mod(),
                    style: move || {
                        let large_text = use_theme().text_scale >= 1.5;
                        if large_text {
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .flex_basis_pct(0.0)
                                .min_width_px(0.0)
                                .overflow_y(Overflow::Auto)
                                .at(
                                    MediaQuery::max_width(899),
                                    RowPatch::new()
                                        .flex_basis(Dimension::Auto)
                                        .flex_grow(0.0)
                                        .overflow_y(Overflow::Visible),
                                )
                        } else {
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .flex_basis_pct(0.0)
                                .min_width_px(0.0)
                                .min_height_px(0.0)
                                .overflow_y(Overflow::Auto)
                                .at(
                                    MediaQuery::max_width(899),
                                    RowPatch::new()
                                        .flex_basis(Dimension::Auto)
                                        .flex_grow(0.0)
                                        .overflow_y(Overflow::Visible),
                                )
                        }
                    },
                ) {
                    Node(style: main_pad_style) {
                        if !search_query.with(|q| q.trim().is_empty()) {
                            Node(
                                test_id: "ks-search-banner",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .gap(8.0)
                                        .padding(12.0)
                                        .radius(10.0)
                                        .bg(theme.surface.raised)
                                        .border(1.0, theme.border.default)
                                },
                            ) {
                                Text(
                                    move || {
                                        let q = search_query.get();
                                        let len = matching_sections.with(Vec::len);
                                        format!("Filter: \"{q}\" ({len} matching section(s))")
                                    },
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.ui.size)
                                            .line_height_ratio(theme.typography.ui.line_height)
                                            .font_weight(600)
                                            .color(theme.text.primary)
                                    },
                                )
                                Button(
                                    test_id: "ks-search-clear",
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| search_query.set(String::new()),
                                ) {
                                    Text(move || copy("Clear Filter", pseudo_memo.get()))
                                }
                            }
                        }

                        if matching_sections.with(Vec::is_empty) {
                            Node(
                                test_id: "ks-search-empty",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .padding(28.0)
                                        .radius(12.0)
                                        .bg(theme.surface.raised)
                                        .border(1.0, theme.border.default)
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0)
                                },
                            ) {
                                Text(
                                    move || copy("No matching components", pseudo_memo.get()),
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.title.size)
                                            .line_height_ratio(theme.typography.title.line_height)
                                            .font_weight(700)
                                            .color(theme.text.primary)
                                    },
                                )
                                Text(
                                    move || {
                                        copy(
                                            "Try searching for button, combobox, datepicker, dialog, virtuallist, canvas, or errorboundary.",
                                            pseudo_memo.get(),
                                        )
                                    },
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.ui.size)
                                            .line_height_ratio(theme.typography.ui.line_height)
                                            .color(theme.text.tertiary)
                                    },
                                )
                            }
                        }

                        for sec_sig in matching_sections key |sec: &GallerySection| *sec as u8 {
                            match sec_sig.get() {
                                GallerySection::Overview => {
                                    sections::overview::OverviewSection(handle: handle)
                                }
                                GallerySection::Forms => {
                                    sections::forms::FormsSection(handle: handle)
                                }
                                GallerySection::Selection => {
                                    sections::selection::SelectionSection(handle: handle)
                                }
                                GallerySection::Overlays => {
                                    sections::overlays::OverlaysSection(handle: handle)
                                }
                                GallerySection::Layout => {
                                    sections::layout::LayoutSection(handle: handle)
                                }
                                GallerySection::Motion => {
                                    sections::motion::MotionSection(handle: handle)
                                }
                                GallerySection::Vector => {
                                    sections::vector::VectorSection(handle: handle)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
