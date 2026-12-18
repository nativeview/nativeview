//! Isolated mini-app (`OrderCardApp`), demo routes, and custom `"demo.cart"` `ViewDevToolsPlugin`
//! inspected inside the `"devtools-sandbox"` docs playground.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{DevToolsPluginMeta, PluginActionDesc, PluginValue};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_router::{QueryParams, Routable, RouterState};
use nativeview_style::{SemanticColor, ThemeValues, TypedStyle};
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_kv, dt_row, dt_scroll_pane, dt_section, dt_toolbar,
};
use nativeview_view::devtools::{DevToolsConsoleLog, ViewDevToolsPlugin};
use nativeview_view::{component, view, IntoAnyView, Text, View};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum MiniRoute {
    Overview,
    Order(u32),
    Settings,
}

impl Routable for MiniRoute {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        let trimmed = path.trim_matches('/');
        match trimmed {
            "" | "overview" => Some(Self::Overview),
            "settings" => Some(Self::Settings),
            other => other
                .strip_prefix("orders/")
                .and_then(|id| id.parse::<u32>().ok())
                .map(Self::Order),
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::Overview => "/overview".to_owned(),
            Self::Order(id) => format!("/orders/{id}"),
            Self::Settings => "/settings".to_owned(),
        }
    }

    fn title(&self) -> Option<&'static str> {
        Some(match self {
            Self::Overview => "Overview",
            Self::Order(_) => "Order Detail",
            Self::Settings => "Settings",
        })
    }
}

/// Plain non-signal state shared cleanly across the isolated inspected app surface and runtime
/// DevTools plugin surfaces without crossing `ReactiveRuntime` boundaries.
pub(super) struct SandboxData {
    pub cart_items: u32,
    pub priority: bool,
    pub theme: ThemeValues,
    pub rtl: bool,
}

/// Signals owned strictly by the inspected app's own `ReactiveRuntime`.
#[derive(Clone)]
pub(super) struct MiniAppSignals {
    pub cart_items: Signal<u32>,
    pub priority: Signal<bool>,
    pub theme: LocalSignal<ThemeValues>,
    pub rtl: Signal<bool>,
    pub route_rev: Signal<u64>,
}

impl MiniAppSignals {
    /// Creates all signals inside the currently active (inspected app) `ReactiveRuntime`.
    pub(super) fn create_in_current_runtime(data: &SandboxData) -> Self {
        Self {
            cart_items: Signal::new(data.cart_items),
            priority: Signal::new(data.priority),
            theme: LocalSignal::new(data.theme.clone()),
            rtl: Signal::new(data.rtl),
            route_rev: Signal::new(0u64),
        }
    }

    /// Synchronizes inner signals from `data` (must be called inside `surface.run_in_runtime`).
    pub(super) fn sync_from(&self, data: &SandboxData) {
        if self.cart_items.get() != data.cart_items {
            self.cart_items.set(data.cart_items);
        }
        if self.priority.get() != data.priority {
            self.priority.set(data.priority);
        }
        self.theme.set(data.theme.clone());
        if self.rtl.get() != data.rtl {
            self.rtl.set(data.rtl);
        }
        self.route_rev.set(self.route_rev.get().wrapping_add(1));
    }
}

#[component]
pub(super) fn OrderCardApp(
    signals: MiniAppSignals,
    shared: Rc<RefCell<SandboxData>>,
    router: Rc<RefCell<RouterState<MiniRoute>>>,
    console: Arc<DevToolsConsoleLog>,
) -> impl View {
    let s_bg = signals.clone();
    let s_card = signals.clone();
    let s_title = signals.clone();
    let s_route = signals.clone();
    let s_route_text = signals.clone();
    let s_cart = signals.clone();
    let s_prio_style = signals.clone();
    let s_prio_text = signals.clone();
    let s_inc = signals.clone();
    let s_toggle = signals.clone();
    let s_nav_order = signals.clone();
    let s_nav_settings = signals.clone();
    let s_status_box = signals.clone();
    let s_status_txt = signals.clone();
    let s_hint_txt = signals.clone();

    let sh_inc = Rc::clone(&shared);
    let sh_toggle = Rc::clone(&shared);

    let r_label = Rc::clone(&router);
    let r_order = Rc::clone(&router);
    let r_settings = Rc::clone(&router);

    let c_inc = Arc::clone(&console);
    let c_toggle = Arc::clone(&console);
    let c_order = Arc::clone(&console);
    let c_settings = Arc::clone(&console);
    let c_warn = Arc::clone(&console);

    let theme = signals.theme;
    let btn_style = move |bg: SemanticColor, fg: SemanticColor| {
        move || {
            let tv = theme.get();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .padding_xy(8.0, 5.0)
                .border_radius(6.0)
                .bg(tv.color(bg))
                .text_color(tv.color(fg))
                .font_size(11.0)
                .font_weight(600)
        }
    };

    view! {
        Node(
            test_id: "sandbox-app-root",
            style: move || {
                let tv = s_bg.theme.get();
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .flex_col()
                    .gap(10.0)
                    .padding(12.0)
                    .bg(tv.color(SemanticColor::Background))
                    .text_color(tv.color(SemanticColor::Foreground))
            },
        ) {
            Node(
                test_id: "order-hero-card",
                style: move || {
                    let tv = s_card.theme.get();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(8.0)
                        .padding(12.0)
                        .border_radius(tv.base_radius)
                        .border_width(1.0)
                        .border_color(tv.color(SemanticColor::Border))
                        .bg(tv.color(SemanticColor::Card))
                },
            ) {
                Node(
                    test_id: "order-header-row",
                    style: move || {
                        let rtl = s_title.rtl.get();
                        let base = TypedStyle::new()
                            .width_pct(100.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(6.0);
                        if rtl {
                            base.flex_row_reverse()
                        } else {
                            base.flex_row()
                        }
                    },
                ) {
                    Node(
                        test_id: "order-title",
                        style: TypedStyle::new().font_size(13.0).font_weight(700),
                    ) {
                        Text("Order 1042")
                    }
                    Node(
                        test_id: "order-priority-badge",
                        style: move || {
                            let tv = s_prio_style.theme.get();
                            let urgent = s_prio_style.priority.get();
                            TypedStyle::new()
                                .padding_xy(6.0, 2.0)
                                .border_radius(4.0)
                                .bg(if urgent {
                                    tv.color(SemanticColor::Warning)
                                } else {
                                    tv.color(SemanticColor::Secondary)
                                })
                                .text_color(if urgent {
                                    tv.color(SemanticColor::WarningForeground)
                                } else {
                                    tv.color(SemanticColor::Foreground)
                                })
                                .font_size(10.0)
                                .font_weight(600)
                        },
                    ) {
                        Text(move || {
                            if s_prio_text.priority.get() {
                                "EXPRESS".to_owned()
                            } else {
                                "STANDARD".to_owned()
                            }
                        })
                    }
                }
                Node(
                    test_id: "order-route-readout",
                    style: move || {
                        let tv = s_route.theme.get();
                        TypedStyle::new()
                            .font_size(11.0)
                            .text_color(tv.color(SemanticColor::MutedForeground))
                    },
                ) {
                    Text(move || {
                        let _ = s_route_text.route_rev.get();
                        let path = r_label.borrow().current().route.to_path();
                        let dir = if s_route_text.rtl.get() { "RTL" } else { "LTR" };
                        format!("Route: {path} · Dir: {dir}")
                    })
                }
                Node(
                    test_id: "order-cart-readout",
                    style: TypedStyle::new().font_size(12.0).font_weight(600),
                ) {
                    Text(move || format!("Cart items: {}", s_cart.cart_items.get()))
                }
            }
            Node(
                test_id: "order-actions-row",
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(6.0),
            ) {
                Node(
                    test_id: "sandbox-btn-add",
                    style: btn_style(SemanticColor::Primary, SemanticColor::PrimaryForeground),
                    on_press: move |_| {
                        let next = s_inc.cart_items.get() + 1;
                        s_inc.cart_items.set(next);
                        sh_inc.borrow_mut().cart_items = next;
                        c_inc.info("cart", format!("Added item #{next}"));
                    },
                ) {
                    Text("+ Add Item")
                }
                Node(
                    test_id: "sandbox-btn-priority",
                    style: btn_style(SemanticColor::Secondary, SemanticColor::SecondaryForeground),
                    on_press: move |_| {
                        let next = !s_toggle.priority.get();
                        s_toggle.priority.set(next);
                        sh_toggle.borrow_mut().priority = next;
                        c_toggle.info(
                            "orders",
                            if next {
                                "Switched to EXPRESS"
                            } else {
                                "Switched to STANDARD"
                            },
                        );
                    },
                ) {
                    Text("Toggle Priority")
                }
                Node(
                    test_id: "sandbox-btn-order42",
                    style: btn_style(SemanticColor::Success, SemanticColor::SuccessForeground),
                    on_press: move |_| {
                        let _ = r_order.borrow_mut().push(MiniRoute::Order(42));
                        s_nav_order.route_rev.set(s_nav_order.route_rev.get() + 1);
                        c_order.info("router", "Pushed /orders/42");
                    },
                ) {
                    Text("Go /orders/42")
                }
                Node(
                    test_id: "sandbox-btn-settings",
                    style: btn_style(SemanticColor::Info, SemanticColor::InfoForeground),
                    on_press: move |_| {
                        let _ = r_settings.borrow_mut().push(MiniRoute::Settings);
                        s_nav_settings
                            .route_rev
                            .set(s_nav_settings.route_rev.get() + 1);
                        c_settings.info("router", "Pushed /settings");
                    },
                ) {
                    Text("Go /settings")
                }
                Node(
                    test_id: "sandbox-btn-warn",
                    style: btn_style(SemanticColor::Warning, SemanticColor::WarningForeground),
                    on_press: move |_| {
                        c_warn.warn("inventory", "Low stock warning on SKU-42");
                    },
                ) {
                    Text("Emit Warning")
                }
            }
            Node(
                test_id: "order-traits-card",
                style: move || {
                    let tv = s_status_box.theme.get();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(4.0)
                        .padding(10.0)
                        .border_radius(tv.base_radius)
                        .border_width(1.0)
                        .border_color(tv.color(SemanticColor::Border))
                        .bg(tv.color(SemanticColor::Surface))
                },
            ) {
                Node(
                    test_id: "order-traits-readout",
                    style: TypedStyle::new().font_size(11.0).font_weight(600),
                ) {
                    Text(move || {
                        let tv = s_status_txt.theme.get();
                        let mode = if tv.is_dark { "Dark" } else { "Light" };
                        format!("Theme: {mode} · Radius: {:.0}px", tv.base_radius)
                    })
                }
                Node(
                    test_id: "order-inspector-hint",
                    style: move || {
                        let tv = s_hint_txt.theme.get();
                        TypedStyle::new()
                            .font_size(10.0)
                            .text_color(tv.color(SemanticColor::MutedForeground))
                    },
                ) {
                    Text("Inspect #order-hero-card in Elements, or open Theme & Env, Router, Console, and Cart tabs.")
                }
            }
        }
    }
}

pub(super) fn build_cart_plugin(
    shared: Rc<RefCell<SandboxData>>,
    console: Arc<DevToolsConsoleLog>,
) -> ViewDevToolsPlugin {
    let sh_ui = Rc::clone(&shared);
    let sh_node = Rc::clone(&shared);
    let sh_snap = Rc::clone(&shared);
    let sh_act = Rc::clone(&shared);

    let c_add = Arc::clone(&console);
    let c_reset = Arc::clone(&console);
    let c_act = Arc::clone(&console);

    ViewDevToolsPlugin::new(
        DevToolsPluginMeta {
            id: "demo.cart".to_owned(),
            title: "Cart".to_owned(),
            category: "state".to_owned(),
            has_ui: true,
            has_node_inspector: true,
            actions: vec![
                PluginActionDesc {
                    name: "add_item".to_owned(),
                    description: "Increment demo cart item count".to_owned(),
                    params: vec![],
                },
                PluginActionDesc {
                    name: "reset".to_owned(),
                    description: "Reset cart count to 0".to_owned(),
                    params: vec![],
                },
            ],
        },
        move |ctx| {
            let pal = move || ctx.palette();
            let rev = LocalSignal::new(0u64);
            let sh_add = Rc::clone(&sh_ui);
            let sh_reset = Rc::clone(&sh_ui);
            let sh_read = Rc::clone(&sh_ui);
            let c_btn_add = Arc::clone(&c_add);
            let c_btn_reset = Arc::clone(&c_reset);
            dt_scroll_pane(
                pal,
                vec![
                    dt_toolbar(
                        pal,
                        vec![
                            dt_badge("CUSTOM NV02 PLUGIN", pal().accent_fg, pal().accent),
                            dt_button("demo-cart-add", "+ Add Item", pal, move || {
                                let next = {
                                    let mut d = sh_add.borrow_mut();
                                    d.cart_items += 1;
                                    d.cart_items
                                };
                                rev.set(rev.get().wrapping_add(1));
                                c_btn_add
                                    .info("demo.cart", format!("Plugin incremented cart to {next}"));
                            }),
                            dt_button("demo-cart-reset", "Reset", pal, move || {
                                sh_reset.borrow_mut().cart_items = 0;
                                rev.set(rev.get().wrapping_add(1));
                                c_btn_reset.warn("demo.cart", "Plugin reset cart to 0");
                            }),
                        ],
                    )
                    .into_any_view(),
                    dt_section(
                        "Live Cart State",
                        pal,
                        vec![
                            dt_row(vec![
                                dt_kv("Plugin ID", "demo.cart", pal),
                                dt_kv("Transport", "NV02 SubtreeMirror", pal),
                            ]),
                            Text(move || {
                                let _ = ctx.refresh_tick.get();
                                let _ = rev.get();
                                let d = sh_read.borrow();
                                let tier = if d.priority { "EXPRESS" } else { "STANDARD" };
                                format!("Items in cart: {} · Shipping: {tier}", d.cart_items)
                            })
                            .into_any_view(),
                        ],
                    )
                    .into_any_view(),
                ],
            )
            .into_any_view()
        },
    )
    .with_node_section(move |nid, ctx| {
        let pal = move || ctx.palette();
        let count = sh_node.borrow().cart_items;
        Some(dt_kv(
            "Cart Context",
            format!("{count} items (node #{})", nid.raw()),
            pal,
        ))
    })
    .with_snapshot(move |_| {
        let d = sh_snap.borrow();
        PluginValue::map([
            ("items", PluginValue::Int(d.cart_items as i64)),
            ("express", PluginValue::Bool(d.priority)),
        ])
    })
    .with_action_handler(move |action, _args, _ctx| match action {
        "add_item" => {
            let next = {
                let mut d = sh_act.borrow_mut();
                d.cart_items += 1;
                d.cart_items
            };
            c_act.info("demo.cart", format!("Action add_item -> {next}"));
            Ok(PluginValue::Int(next as i64))
        }
        "reset" => {
            sh_act.borrow_mut().cart_items = 0;
            c_act.warn("demo.cart", "Action reset -> 0");
            Ok(PluginValue::Int(0))
        }
        other => Err(format!("unknown action `{other}`")),
    })
}
