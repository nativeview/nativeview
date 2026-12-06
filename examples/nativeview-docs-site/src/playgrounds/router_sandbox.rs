//! Interactive `"router-sandbox"` demo powered by real `nativeview-router` stack, tabs, modal,
//! and guard transitions with live route path and history depth display.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_router::{GuardDecision, QueryParams, Routable, RouterState, guard_fn};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Switch, use_theme};
use nativeview_view::{component, AnyView, Match, Node, Text, View};

pub const ROUTER_SANDBOX_SOURCE: &str = r#"use nativeview_router::{GuardDecision, Routable, RouterState, guard_fn};

#[derive(Debug, Clone, PartialEq, Eq)]
enum AppRoute { Home, Feed, Item(u32), Admin, Login, QuickModal }

let mut router = RouterState::new(AppRoute::Home);
router.add_guard(guard_fn(|ctx| {
    if ctx.to == AppRoute::Admin && !is_authed {
        GuardDecision::Redirect(AppRoute::Login)
    } else {
        GuardDecision::Allow
    }
}));
router.push(AppRoute::Item(42))?;
router.open_modal(AppRoute::QuickModal)?;"#;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SandboxRoute {
    Home,
    Feed,
    Item(u32),
    Admin,
    Settings,
    Login,
    ComposeModal,
}

impl Routable for SandboxRoute {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        let trimmed = path.trim_matches('/');
        if trimmed.is_empty() {
            return Some(Self::Home);
        }
        match trimmed {
            "feed" => Some(Self::Feed),
            "admin" => Some(Self::Admin),
            "settings" => Some(Self::Settings),
            "login" => Some(Self::Login),
            "compose" => Some(Self::ComposeModal),
            other => other
                .strip_prefix("items/")
                .and_then(|id| id.parse::<u32>().ok())
                .map(Self::Item),
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::Home => "/".to_string(),
            Self::Feed => "/feed".to_string(),
            Self::Item(id) => format!("/items/{id}"),
            Self::Admin => "/admin".to_string(),
            Self::Settings => "/settings".to_string(),
            Self::Login => "/login".to_string(),
            Self::ComposeModal => "/compose".to_string(),
        }
    }

    fn title(&self) -> Option<&'static str> {
        Some(match self {
            Self::Home => "Home",
            Self::Feed => "Activity Feed",
            Self::Item(_) => "Item Detail",
            Self::Admin => "Admin Console",
            Self::Settings => "Settings",
            Self::Login => "Sign In (Guard Redirect)",
            Self::ComposeModal => "Quick Compose Modal",
        })
    }
}

fn build_router_with_guard(guard_enabled: bool) -> RouterState<SandboxRoute> {
    let mut router = RouterState::new(SandboxRoute::Home);
    if guard_enabled {
        router.add_guard(guard_fn(|ctx| {
            if *ctx.to == SandboxRoute::Admin {
                GuardDecision::Redirect(SandboxRoute::Login)
            } else {
                GuardDecision::Allow
            }
        }));
    }
    router
}

#[component]
pub fn RouterSandboxDemo() -> impl View {
    let guard_enabled = Signal::new(true);
    let router = LocalSignal::new(build_router_with_guard(true));
    let next_item_id = Signal::new(42u32);
    let last_event = Signal::new("Initialized stack at /".to_string());

    let modal_badge = Match::new(
        move || router.with(|r| r.active_modal().map(|m| m.route.to_path())),
        move |opt_path: &Option<String>| {
            opt_path.as_ref().map(|modal_path| {
                Badge::new(format!("Modal: {modal_path}"))
                    .test_id("pg-router-modal-badge")
                    .variant(BadgeVariant::Warning)
            })
        },
    );

    let stack_badges = Match::new(
        move || {
            router.with(|r| {
                r.entries()
                    .iter()
                    .map(|e| e.route.to_path())
                    .collect::<Vec<_>>()
            })
        },
        move |trail: &Vec<String>| {
            trail
                .iter()
                .map(|seg| AnyView::new(Badge::new(seg.clone()).variant(BadgeVariant::Neutral)))
                .collect::<Vec<_>>()
        },
    );

    Node::new()
        .test_id("pg-router-root")
        .style(TypedStyle::col().width_pct(100.0).gap(12.0))
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0)
                        .padding(10.0)
                        .radius(8.0)
                        .bg(theme.surface.raised)
                        .border(1.0, theme.border.default)
                })
                .child(
                    Node::new()
                        .style(TypedStyle::row().align(FlexAlign::Center).gap(8.0))
                        .child(Badge::new("ROUTE").variant(BadgeVariant::Accent))
                        .child(
                            Text(move || router.with(|r| r.current_route().to_path()))
                                .test_id("pg-router-path")
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(700)
                                        .color(use_theme().text.primary)
                                }),
                        )
                        .child(
                            Text(move || {
                                router.with(|r| {
                                    format!("({})", r.current_route().title().unwrap_or("Route"))
                                })
                            })
                            .style(move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(use_theme().text.secondary)
                            }),
                        ),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().align(FlexAlign::Center).gap(6.0))
                        .child(
                            Badge::new(move || format!("Depth: {}", router.with(RouterState::depth)))
                                .test_id("pg-router-depth")
                                .variant(BadgeVariant::Neutral),
                        )
                        .child(modal_badge),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0)
                        .align(FlexAlign::Center),
                )
                .child(
                    Button::new()
                        .test_id("pg-router-tab-home")
                        .variant(move || {
                            if router.with(|r| *r.current_route() == SandboxRoute::Home) {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        })
                        .size(ButtonSize::Sm)
                        .on_press(move |_| {
                            router.with_mut(|r| {
                                let _ = r.replace(SandboxRoute::Home);
                            });
                            let _ = last_event.set_str("Tab switched -> /");
                        })
                        .children(Text("Tab: Home")),
                )
                .child(
                    Button::new()
                        .test_id("pg-router-tab-feed")
                        .variant(move || {
                            if router.with(|r| *r.current_route() == SandboxRoute::Feed) {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        })
                        .size(ButtonSize::Sm)
                        .on_press(move |_| {
                            router.with_mut(|r| {
                                let _ = r.push(SandboxRoute::Feed);
                            });
                            let _ = last_event.set_str("Pushed /feed");
                        })
                        .children(Text("Tab: Feed")),
                )
                .child(
                    Button::new()
                        .test_id("pg-router-push-item")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_press(move |_| {
                            let id = next_item_id.get();
                            next_item_id.set(id + 1);
                            router.with_mut(|r| {
                                let _ = r.push(SandboxRoute::Item(id));
                            });
                            let _ = last_event.set_str(&format!("Pushed /items/{id}"));
                        })
                        .children(Text(move || format!("Push /items/{}", next_item_id.get()))),
                )
                .child(
                    Button::new()
                        .test_id("pg-router-push-admin")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_press(move |_| {
                            let msg = router.with_mut(|r| match r.push(SandboxRoute::Admin) {
                                Ok(tr) if tr.route == SandboxRoute::Login => {
                                    "Guard redirected /admin -> /login".to_string()
                                }
                                Ok(tr) => format!("Allowed -> {}", tr.route.to_path()),
                                Err(err) => format!("Blocked: {err:?}"),
                            });
                            let _ = last_event.set_str(&msg);
                        })
                        .children(Text("Push /admin")),
                )
                .child(
                    Button::new()
                        .test_id("pg-router-pop")
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm)
                        .disabled(move || !router.with(RouterState::can_go_back))
                        .on_press(move |_| {
                            let popped = router.with_mut(|r| r.pop().ok().map(|t| t.route.to_path()));
                            if let Some(p) = popped {
                                let _ = last_event.set_str(&format!("Popped -> {p}"));
                            }
                        })
                        .children(Text("Pop")),
                )
                .child(
                    Button::new()
                        .test_id("pg-router-modal")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_press(move |_| {
                            let had_modal = router.with(|r| r.active_modal().is_some());
                            if had_modal {
                                router.with_mut(|r| {
                                    let _ = r.dismiss_modal();
                                });
                                let _ = last_event.set_str("Dismissed modal overlay");
                            } else {
                                router.with_mut(|r| {
                                    let _ = r.open_modal(SandboxRoute::ComposeModal);
                                });
                                let _ = last_event.set_str("Opened modal /compose");
                            }
                        })
                        .children(Text(move || {
                            if router.with(|r| r.active_modal().is_some()) {
                                "Dismiss Modal"
                            } else {
                                "Open Modal"
                            }
                        })),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(10.0),
                )
                .child(
                    Switch::new()
                        .test_id("pg-router-guard-toggle")
                        .checked(move || guard_enabled.get())
                        .label("Auth Guard (redirect /admin -> /login)")
                        .on_change(move |enabled: bool| {
                            guard_enabled.set(enabled);
                            let cur = router.with(|r| r.current_route().clone());
                            let mut rebuilt = build_router_with_guard(enabled);
                            if cur != SandboxRoute::Home {
                                let _ = rebuilt.replace(cur);
                            }
                            router.set(rebuilt);
                            let _ = last_event.set_str(if enabled {
                                "Auth guard enabled"
                            } else {
                                "Auth guard disabled — /admin unlocked"
                            });
                        }),
                )
                .child(
                    Text(move || last_event.get())
                        .test_id("pg-router-status")
                        .style(move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .color(use_theme().text.secondary)
                        }),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0)
                        .align(FlexAlign::Center),
                )
                .child(Text("Stack:").style(move || {
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(600)
                        .color(use_theme().text.tertiary)
                }))
                .child(stack_badges),
        )
}
