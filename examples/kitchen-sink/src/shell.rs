//! Top-level responsive Kitchen Sink v2 shell: 44 px topbar + Workbench popover, quiet v2
//! collapsible desktop sidebar (`⌘\`), mobile `Sheet` drawer + compact pill strip, RTL
//! `LayoutDirection` + `Locale` / `ReducedMotion` / `TextScale` traits, and `ChromeMode::Minimal`
//! stage-only mode.

use nativeview_abi::{ColorRgba, EdgeInsets, FlexAlign, FlexJustify};
use nativeview_host_services::HostServiceProvider;
use nativeview_interop::traits::{Locale, ReducedMotion, TextScale, TraitOverrides};
use nativeview_reactive::{
    create_effect, provide_context_in_scope, untrack, LocalSignal, Memo, ScopeId, Signal,
    StoredValue,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, CursorKind, FlexWrap, Overflow, OverflowWrap, Scroll, ScrollAxes, Scrollbars, WhiteSpace,
};
use nativeview_tables::{MediaQuery, RowPatch, StylePatchExt};
use nativeview_ui::{
    use_is_apple_platform, use_shortcut, use_theme, Button, ButtonSize, ButtonVariant,
    FocusScopeProvider, ModFlags, PhysicalKeyCode, PresentationPolicyProvider,
    PresenterEffectConfig, Separator, Sheet, SheetEdge, SheetPresenter, ShortcutProvider,
    ShortcutSpec, ThemeProvider, ToastProvider,
};
use nativeview_view::{
    component, table_effect, use_safe_area_insets, view, AriaProps, SafeAreaEdges, SafeAreaInsets,
    ScrollProps, Show, TraitScope, TraitValueScope, View,
};

use crate::i18n_copy::copy;
use crate::sections;
use crate::sidebar::{SidebarFooter, SidebarGroupHeader, SidebarNavItem};
use crate::state::{
    take_or_default_host_services, take_or_default_store, ChromeMode, GalleryGroup, GallerySection,
    KitchenSinkState, SharedHostServices, SharedKitchenSinkStore,
};
use crate::toolbar::KitchenSinkToolbar;

/// Shared reactive state handle passed to section components so every mutation updates both
/// the live reactive signal and the `KitchenSinkModule` persistence store synchronously.
#[derive(Clone, Copy)]
pub struct AppHandle {
    pub state: LocalSignal<KitchenSinkState>,
    pub sidebar_collapsed: Signal<bool>,
    pub mobile_drawer_open: LocalSignal<bool>,
    pub inspector_open: LocalSignal<bool>,
    pub presenter_effect: LocalSignal<PresenterEffectConfig>,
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

    pub fn toggle_inspector(self) -> Result<bool, nativeview_host_services::ServiceError> {
        let next = !self.inspector_open.peek();
        self.host
            .with(|host| {
                host.invoke_sync(
                    nativeview_abi::SERVICE_WINDOW,
                    nativeview_abi::METHOD_WINDOW_SET_INSPECTOR,
                    &[],
                )
            })
            .map(|_| {
                self.inspector_open.set(next);
                next
            })
    }
}

/// Root interactive Kitchen Sink gallery component.
#[component]
pub fn KitchenSinkApp() -> impl View {
    nativeview_motion::register_motion_style_hook();
    let shared_store = take_or_default_store();
    let shared_host = take_or_default_host_services();
    let initial_state = shared_store
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let state = LocalSignal::new(initial_state);
    let sidebar_collapsed = Signal::new(false);
    let mobile_drawer_open = LocalSignal::new(false);
    let inspector_open = LocalSignal::new(false);
    let presenter_effect = LocalSignal::new(PresenterEffectConfig::CARD);
    // Root context: the module updates host environment (OS appearance, props) in place through it.
    provide_context_in_scope(ScopeId::ROOT, state);
    let handle = AppHandle {
        state,
        sidebar_collapsed,
        mobile_drawer_open,
        inspector_open,
        presenter_effect,
        store: StoredValue::new(shared_store),
        host: StoredValue::new(shared_host),
    };

    let theme_fn = move || state.with(KitchenSinkState::build_theme);
    let trait_overrides_fn = move || {
        state.with(|st| {
            let mut ov = TraitOverrides::new().with::<Locale>(Locale::new(st.locale.tag()));
            // The workbench switch forces reduced motion on; off, the OS preference applies.
            if st.reduced_motion {
                ov.set::<ReducedMotion>(true);
            }
            if let Some(p) = st.text_scale_override {
                ov.set::<TextScale>(p.scale());
            }
            ov
        })
    };

    TraitScope::new(
        trait_overrides_fn,
        view! {
            FocusScopeProvider {
                PresentationPolicyProvider(policy: move || state.with(|st| st.presentation.to_policy())) {
                    ThemeProvider(theme: theme_fn) {
                        ShortcutProvider {
                            ToastProvider(max_visible: 5, render_viewport: true) {
                                KitchenSinkShortcuts(handle: handle)
                                SheetPresenter(
                                    test_id: "ks-sheet-presenter",
                                    effect: move || handle.presenter_effect.get(),
                                ) {
                                    KitchenSinkShell(handle: handle)
                                }
                            }
                        }
                    }
                }
            }
        },
    )
}

#[component]
fn KitchenSinkShortcuts(handle: AppHandle) -> impl View {
    let alt_mod = if use_is_apple_platform() {
        ModFlags::CTRL
    } else {
        ModFlags::META
    };
    let toggle_sidebar = move || {
        if handle.with_state(|st| st.chrome_mode == ChromeMode::Full) {
            handle
                .sidebar_collapsed
                .set(!handle.sidebar_collapsed.peek());
        }
    };
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::Backslash),
        toggle_sidebar,
    );
    use_shortcut(
        ShortcutSpec::physical(alt_mod, PhysicalKeyCode::Backslash),
        toggle_sidebar,
    );
}

#[component]
fn KitchenSinkShell(handle: AppHandle) -> impl View {
    let search_query = LocalSignal::new(String::new());
    let pseudo_memo = Memo::new(move || handle.with_state(|st| st.pseudo_locale));
    let active_section = Memo::new(move || handle.with_state(|st| st.active_section));
    let full_chrome = Memo::new(move || handle.with_state(|st| st.chrome_mode == ChromeMode::Full));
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
        handle.mobile_drawer_open.set(false);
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

    let main_pad_style = move || {
        let minimal = !full_chrome.get();
        let safe = use_safe_area_insets();
        let sidebar_shown_wide = !minimal && !handle.sidebar_collapsed.get();
        let is_rtl = handle.with_state(|st| st.locale.is_rtl());
        let wide_left = if sidebar_shown_wide && !is_rtl { 0.0 } else { safe.left };
        let wide_right = if sidebar_shown_wide && is_rtl { 0.0 } else { safe.right };
        let bottom = (if minimal { 24.0 } else { 104.0 }) + safe.bottom;
        TypedStyle::new()
            .width_pct(100.0)
            .max_width_px(1080.0)
            .flex_col()
            .padding_insets(EdgeInsets {
                top: 24.0,
                right: 28.0 + wide_right,
                bottom,
                left: 28.0 + wide_left,
            })
            .gap(20.0)
            .at(
                MediaQuery::max_width(899),
                RowPatch::new().padding_insets(EdgeInsets {
                    top: 24.0,
                    right: 28.0 + safe.right,
                    bottom,
                    left: 28.0 + safe.left,
                }),
            )
            .at(
                MediaQuery::max_width(639),
                RowPatch::new()
                    .padding_insets(EdgeInsets {
                        top: 14.0,
                        right: 14.0 + safe.right,
                        bottom,
                        left: 14.0 + safe.left,
                    })
                    .gap(16.0),
            )
    };

    view! {
        Node(
            test_id: "kitchen-sink-root",
            style: move || {
                let theme = use_theme();
                let dir = handle.with_state(KitchenSinkState::layout_direction);
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .flex_col()
                    .direction(dir)
                    // Long identifiers, preset codes and labels must reflow at large text sizes.
                    .overflow_wrap(OverflowWrap::Anywhere)
                    .bg(theme.surface.base)
                    .color_scheme(theme.scheme())
                    .overflow_x(Overflow::Hidden)
                    .overflow_y(Overflow::Hidden)
            },
        ) {
            {Show::new(
                move || full_chrome.get(),
                move || view! {
                    KitchenSinkToolbar(
                        handle: handle,
                        search_query: search_query,
                        pseudo_memo: pseudo_memo,
                    )

                    Separator(margin: 0.0)

                    // Mobile compact section pill strip (< 900px): single-row horizontal scroller
                    // pinned below topbar so Dynamic Type / landscape never starve `ks-main-scroll`.
                    Node(
                        test_id: "ks-mobile-nav",
                        show_on: MediaQuery::max_width(899),
                        with: ScrollProps::new()
                            .axes(ScrollAxes::Horizontal)
                            .scrollbars(Scrollbars::Never),
                        style: move || {
                            let theme = use_theme();
                            let safe = use_safe_area_insets();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .flex_wrap(FlexWrap::NoWrap)
                                .align_items(FlexAlign::Center)
                                .gap(4.0)
                                .padding_insets(EdgeInsets {
                                    top: 6.0,
                                    right: 10.0 + safe.right,
                                    bottom: 6.0,
                                    left: 10.0 + safe.left,
                                })
                                .bg(theme.surface.subtle)
                                .overflow_x(Overflow::Auto)
                                .overflow_y(Overflow::Hidden)
                                .flex_shrink(0.0)
                        },
                    ) {
                        for sec in GallerySection::ALL {
                            Node(
                                debug_id: format!("ks-mobile-tab-{}", sec.id()),
                                test_id: format!("ks-mobile-tab-{}", sec.id()),
                                with: sections::focusable_mod(),
                                aria: AriaProps::new().role(AriaRole::Button),
                                style: move || {
                                    let theme = use_theme();
                                    let empty_q = search_query.with(|q| q.trim().is_empty());
                                    let on = empty_q && active_section.get() == sec;
                                    let hover = theme.state.hover;
                                    TypedStyle::new()
                                        .flex_shrink(0.0)
                                        .padding_xy(9.0, 4.0)
                                        .radius(theme.radius.sm)
                                        .bg(if on {
                                            theme.state.active
                                        } else {
                                            ColorRgba::TRANSPARENT
                                        })
                                        .cursor(CursorKind::Pointer)
                                        .on_hover_with(|p| p.bg(hover))
                                },
                                on_press: move |_| select_section(sec),
                            ) {
                                Text(
                                    move || copy(sec.short_label(), pseudo_memo.get()),
                                    style: move || {
                                        let theme = use_theme();
                                        let empty_q = search_query.with(|q| q.trim().is_empty());
                                        let on = empty_q && active_section.get() == sec;
                                        TypedStyle::new()
                                            .font_size(theme.typography.label.size)
                                            .font_weight(if on { 600 } else { 400 })
                                            .white_space(WhiteSpace::NoWrap)
                                            .color(if on {
                                                theme.text.primary
                                            } else {
                                                theme.text.secondary
                                            })
                                    },
                                )
                            }
                        }
                    }

                    Node(
                        show_on: MediaQuery::max_width(899),
                        style: move || {
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_px(1.0)
                                .bg(use_theme().border.subtle)
                                .flex_shrink(0.0)
                        },
                    )

                    // Mobile slide-over navigation drawer (< 900px)
                    Sheet(
                        open: move || handle.mobile_drawer_open.get(),
                        edge: SheetEdge::Leading,
                        width_px: 280.0,
                        title: move || copy("Sections", pseudo_memo.get()),
                        close_label: "Close",
                        close_test_id: "ks-mobile-drawer-close",
                        accessibility_label: "Gallery sections drawer",
                        previous_focus: "ks-mobile-menu-toggle",
                        test_id: "ks-mobile-drawer",
                        on_close: move |()| handle.mobile_drawer_open.set(false),
                    ) {
                        Node(
                            aria: AriaProps::new()
                                .role(AriaRole::Navigation)
                                .label("Mobile gallery sections"),
                            class: "flex-col gap-0.5 w-full",
                        ) {
                            for (idx, grp) in GalleryGroup::ALL.into_iter().enumerate() {
                                SidebarGroupHeader(
                                    label: grp.label(),
                                    first: idx == 0,
                                    pseudo: pseudo_memo,
                                )
                                for &sec in grp.sections() {
                                    SidebarNavItem(
                                        section: sec,
                                        id_prefix: "ks-drawer-nav-",
                                        active: move || {
                                            search_query.with(|q| q.trim().is_empty())
                                                && active_section.get() == sec
                                        },
                                        pseudo: pseudo_memo,
                                        on_select: move |()| select_section(sec),
                                    )
                                }
                            }
                        }
                    }
                },
            )}

            // Responsive Body: Collapsible Desktop Sidebar + Clean Flat Gallery Canvas
            Node(
                style: move || {
                    let safe = use_safe_area_insets();
                    let top = if full_chrome.get() { 0.0 } else { safe.top };
                    TypedStyle::new()
                        .flex_row()
                        .width_pct(100.0)
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_height_px(0.0)
                        .overflow(Overflow::Hidden)
                        .padding_top(top)
                        .at(MediaQuery::max_width(899), RowPatch::new().flex_col())
                },
            ) {
                // Desktop collapsible quiet v2 left sidebar (>= 900px)
                {Show::new(
                    move || full_chrome.get() && !handle.sidebar_collapsed.get(),
                    move || view! {
                        Node(
                            test_id: "ks-desktop-sidebar",
                            with: sections::tv_focus_group("ks-sidebar"),
                            show_on: MediaQuery::min_width(900),
                            style: move || {
                                let theme = use_theme();
                                let safe = use_safe_area_insets();
                                let is_rtl = handle.with_state(|st| st.locale.is_rtl());
                                let lead_safe = if is_rtl { safe.right } else { safe.left };
                                TypedStyle::new()
                                    .width_px(theme.scaled_control_px(248.0).min(300.0) + lead_safe)
                                    .flex_shrink(0.0)
                                    .flex_col()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .padding_insets(EdgeInsets {
                                        top: 14.0,
                                        right: 12.0 + if is_rtl { safe.right } else { 0.0 },
                                        bottom: 14.0 + safe.bottom,
                                        left: 12.0 + if is_rtl { 0.0 } else { safe.left },
                                    })
                                    .gap(16.0)
                                    .bg(theme.surface.subtle)
                                    .overflow_y(Overflow::Auto)
                            },
                        ) {
                            Node(
                                aria: AriaProps::new()
                                    .role(AriaRole::Navigation)
                                    .label("Gallery sections"),
                                class: "flex-col gap-0.5 w-full",
                            ) {
                                for (idx, grp) in GalleryGroup::ALL.into_iter().enumerate() {
                                    SidebarGroupHeader(
                                        label: grp.label(),
                                        first: idx == 0,
                                        pseudo: pseudo_memo,
                                    )
                                    for &sec in grp.sections() {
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
                            }

                            SidebarFooter(handle: handle, pseudo: pseudo_memo)
                        }
                        Node(
                            show_on: MediaQuery::min_width(900),
                            style: move || {
                                TypedStyle::new()
                                    .width_px(1.0)
                                    .bg(use_theme().border.subtle)
                                    .flex_shrink(0.0)
                            },
                        )
                    },
                )}

                // Main scrollable gallery surface (always pinned beneath topbar & mobile nav)
                Node(
                    test_id: "ks-main-scroll",
                    with: ScrollProps::new(),
                    with: reset_scroll_mod(),
                    style: TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .flex_basis_pct(0.0)
                        .min_width_px(0.0)
                        .min_height_px(0.0)
                        .overflow_y(Overflow::Auto),
                ) {
                    Node(style: main_pad_style) {
                        {TraitValueScope::<SafeAreaInsets, _>::new(
                            || use_safe_area_insets().consuming(SafeAreaEdges::ALL),
                            view! {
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
                                                .padding_xy(12.0, 8.0)
                                                .radius(theme.radius.md)
                                                .bg(theme.surface.subtle)
                                                .border(1.0, theme.border.subtle)
                                        },
                                    ) {
                                        Text(
                                            move || {
                                                let q = search_query.get();
                                                let len = matching_sections.with(Vec::len);
                                                format!("Filter: \"{q}\" ({len} matching section(s))")
                                            },
                                            class: "text-sm font-medium text-foreground",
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
                                                .flex_col()
                                                .align_items(FlexAlign::Center)
                                                .gap(6.0)
                                                .padding(28.0)
                                                .radius(theme.radius.lg)
                                                .bg(theme.surface.subtle)
                                                .border(1.0, theme.border.subtle)
                                        },
                                    ) {
                                        Text(
                                            move || copy("No matching components", pseudo_memo.get()),
                                            class: "text-base font-semibold text-foreground",
                                        )
                                        Text(
                                            move || {
                                                copy(
                                                    "Try searching for button, combobox, datepicker, dialog, virtuallist, canvas, or errorboundary.",
                                                    pseudo_memo.get(),
                                                )
                                            },
                                            class: "text-sm text-muted-foreground",
                                        )
                                    }
                                }

                                for sec_sig in matching_sections key |sec: &GallerySection| *sec as u8 {
                                    match sec_sig.get() {
                                        GallerySection::Overview => {
                                            sections::overview::OverviewSection(handle: handle)
                                        }
                                        sec => {
                                            {crate::split_sections::lazy_section(sec, handle)}
                                        }
                                    }
                                }
                            },
                        )}
                    }
                }
            }
        }
    }
}
