//! Interactive `view!` UI mounting both an external `Island` (`nv.island`) backed by a
//! self-contained ES module (`data:text/javascript;charset=utf-8,...`) and two in-tree
//! `IslandRegion` boundaries (`IslandTrigger::Load` and `IslandTrigger::Interaction`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_island::{
    Island, IslandConfig, IslandRegion, IslandTrigger, island_storage_key,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{Show, View, component, table_effect, table_fn, view};

/// App slug for the external island.
pub const EXTERNAL_ISLAND_APP: &str = "counter";

/// Unique DOM instance id (`nativeview_island::attr::ISLAND` and `<div data-nv-root id="...">`).
pub const EXTERNAL_ISLAND_INSTANCE: &str = "showcase-counter";

/// Stable `data-testid` for the external `Island` host node.
pub const EXTERNAL_ISLAND_HOST_TEST_ID: &str = "external-island-host";

/// Stable id for the eager `Load` `IslandRegion`.
pub const LOAD_REGION_ID: &str = "region-auto";

/// Stable `data-testid` for the eager `Load` `IslandRegion`.
pub const LOAD_REGION_TEST_ID: &str = "region-load";

/// Stable id for the deferred `Interaction` `IslandRegion`.
pub const INTERACTION_REGION_ID: &str = "region-interactive";

/// Stable `data-testid` for the deferred `Interaction` `IslandRegion`.
pub const INTERACTION_REGION_TEST_ID: &str = "region-interaction";

/// Self-contained inline ES module imported by `nativeview-island-web`'s browser loader.
///
/// Exports `default()` (memoized module init) and `mount_island(app, mountId, config)` returning
/// `{ suspend, resume, reset, unmount }`. Records every lifecycle transition in
/// `document.__nvShowcaseIslandLog`, preserves `'paused'` across `reset()` while suspended, and
/// treats `'destroyed'` as an absorbing terminal state matching `IslandState::Destroyed`.
///
/// Note: inline `data:` module imports are intended for offline self-contained showcases; strict
/// `script-src 'self'` CSPs require serving the island bundle from an allowed origin instead.
pub const EXTERNAL_ISLAND_SRC: &str = concat!(
    "data:text/javascript;charset=utf-8,",
    "const log=(op,id,cfg)=>{",
    "const arr=(document.__nvShowcaseIslandLog??=[]);",
    "arr.push(op+':'+id+(cfg?'('+cfg+')':''));",
    "};",
    "export default async function init(){",
    "document.__nvShowcaseIslandInits=(document.__nvShowcaseIslandInits||0)+1;",
    "}",
    "export function mount_island(app,mountId,config){",
    "let resets=0;let state='mounted';",
    "const el=document.getElementById(mountId);",
    "const paint=()=>{if(el&&state!=='destroyed'){el.setAttribute('data-nv-live','true');",
    "el.textContent='Live island ['+app+'@'+mountId+'] state='+state+' resets='+resets+' cfg='+config;}};",
    "log('mount',mountId,config);paint();",
    "return{",
    "suspend(){if(state==='destroyed')return;state='paused';log('suspend',mountId,'');paint();},",
    "resume(){if(state==='destroyed')return;state='resumed';log('resume',mountId,'');paint();},",
    "reset(){if(state==='destroyed')return;resets+=1;if(state!=='paused')state='mounted';log('reset',mountId,String(resets));paint();},",
    "unmount(){if(state==='destroyed')return;state='destroyed';log('unmount',mountId,'');}",
    "};",
    "}"
);

/// Preset sync room selected into `Island::config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomPreset {
    Lobby,
    Design,
    Release,
}

impl RoomPreset {
    /// Short room slug encoded into `config`.
    #[inline]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Lobby => "lobby",
            Self::Design => "design",
            Self::Release => "release",
        }
    }

    /// Query-encoded config string handed to `mount_island(app, mountId, config)`.
    #[inline]
    pub const fn config_str(self) -> &'static str {
        match self {
            Self::Lobby => "sync=wss%3A%2F%2Fsync.example.test%2Fws&room=lobby",
            Self::Design => "sync=wss%3A%2F%2Fsync.example.test%2Fws&room=design",
            Self::Release => "sync=wss%3A%2F%2Fsync.example.test%2Fws&room=release",
        }
    }

    /// Advances to the next preset.
    #[inline]
    pub const fn next(self) -> Self {
        match self {
            Self::Lobby => Self::Design,
            Self::Design => Self::Release,
            Self::Release => Self::Lobby,
        }
    }
}

/// Root interactive `view!` component for the `nativeview-island` showcase.
#[component]
pub fn IslandShowcaseApp() -> impl View {
    let suspended = LocalSignal::new(false);
    let generation = LocalSignal::new(0u32);
    let room = LocalSignal::new(RoomPreset::Lobby);
    let mounted = LocalSignal::new(true);

    let load_region_modifier = table_fn(|tx, node| {
        tx.edit::<IslandRegion>(node)
            .id(LOAD_REGION_ID)
            .trigger(IslandTrigger::Load);
    });

    let interaction_region_modifier = table_fn(|tx, node| {
        tx.edit::<IslandRegion>(node)
            .id(INTERACTION_REGION_ID)
            .trigger(IslandTrigger::Interaction);
    });

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "island-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(780.0)
                        .padding(20.0)
                        .gap(16.0)
                        .radius(14.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Island Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(20.0)
                                .font_weight(700)
                        },
                    )
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                        Badge(
                            test_id: "badge-room",
                            variant: BadgeVariant::Accent,
                            label: move || format!("room: {}", room.get().slug()),
                        )
                        Badge(
                            test_id: "badge-gen",
                            variant: BadgeVariant::Neutral,
                            label: move || format!("gen: {}", generation.get()),
                        )
                        Badge(
                            test_id: "badge-status",
                            variant: move || {
                                if !mounted.get() {
                                    BadgeVariant::Neutral
                                } else if suspended.get() {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Success
                                }
                            },
                            label: move || {
                                if !mounted.get() {
                                    "unmounted".to_owned()
                                } else if suspended.get() {
                                    "suspended".to_owned()
                                } else {
                                    "active".to_owned()
                                }
                            },
                        )
                    }
                }

                Text(
                    "Exercises external nv.island module loading, lifecycle controls (suspend, resume, generation reset, unmount), and in-tree nv.island.region triggers (load vs interaction).",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(13.0)
                    },
                )

                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Button(
                        test_id: "btn-toggle-suspend",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        on_press: move |()| suspended.set(!suspended.peek()),
                    ) {
                        Text(move || if suspended.get() { "Resume Island" } else { "Suspend Island" })
                    }

                    Button(
                        test_id: "btn-bump-generation",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| generation.set(generation.peek().saturating_add(1)),
                    ) {
                        Text(move || format!("Reset Generation ({})", generation.get()))
                    }

                    Button(
                        test_id: "btn-cycle-room",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| room.set(room.peek().next()),
                    ) {
                        Text(move || format!("Room: {}", room.get().slug()))
                    }

                    Button(
                        test_id: "btn-toggle-mount",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Outline,
                        on_press: move |()| mounted.set(!mounted.peek()),
                    ) {
                        Text(move || if mounted.get() { "Unmount Island" } else { "Mount Island" })
                    }
                }

                {
                    Show::new(move || mounted.get(), move || {
                        let island_mod = table_effect(
                            move || (room.get(), generation.get(), suspended.get()),
                            move |tx, node, &(cur_room, cur_gen, cur_suspended)| {
                                tx.edit::<Island>(node)
                                    .app(EXTERNAL_ISLAND_APP)
                                    .src(EXTERNAL_ISLAND_SRC)
                                    .instance(EXTERNAL_ISLAND_INSTANCE)
                                    .config(cur_room.config_str())
                                    .trigger(IslandTrigger::Load)
                                    .generation(cur_gen)
                                    .suspended(cur_suspended);
                            },
                        );
                        view! {
                            Node(
                                test_id: EXTERNAL_ISLAND_HOST_TEST_ID,
                                with: island_mod,
                                style: TypedStyle::col()
                                    .width_pct(100.0)
                                    .padding(14.0)
                                    .radius(10.0)
                                    .bg(ColorRgba::rgb(15, 23, 42))
                                    .border(1.5, ColorRgba::rgb(56, 189, 248)),
                            )
                        }
                    })
                }

                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0),
                ) {
                    Node(
                        test_id: LOAD_REGION_TEST_ID,
                        with: load_region_modifier,
                        style: TypedStyle::col()
                            .flex_grow(1.0)
                            .padding(12.0)
                            .gap(4.0)
                            .radius(10.0)
                            .bg(ColorRgba::rgb(20, 34, 52))
                            .border(1.0, ColorRgba::rgb(71, 85, 105)),
                    ) {
                        Text(
                            "IslandRegion (trigger = load)",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(226, 232, 240))
                                .font_size(14.0)
                                .font_weight(600),
                        )
                        Text(
                            "Activates in a microtask immediately after commit while keeping children host-owned.",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(148, 163, 184))
                                .font_size(12.0),
                        )
                    }

                    Node(
                        test_id: INTERACTION_REGION_TEST_ID,
                        with: interaction_region_modifier,
                        style: TypedStyle::col()
                            .flex_grow(1.0)
                            .padding(12.0)
                            .gap(4.0)
                            .radius(10.0)
                            .bg(ColorRgba::rgb(30, 27, 56))
                            .border(1.0, ColorRgba::rgb(129, 140, 248)),
                    ) {
                        Text(
                            "IslandRegion (trigger = interaction)",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(226, 232, 240))
                                .font_size(14.0)
                                .font_weight(600),
                        )
                        Text(
                            "Stays static until first pointerdown, focusin, or keydown inside this boundary.",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(165, 180, 252))
                                .font_size(12.0),
                        )
                    }
                }

                Node(
                    test_id: "island-telemetry",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(4.0)
                            .radius(8.0)
                            .bg(theme.surface.sunken)
                            .border(1.0, theme.border.default)
                    },
                ) {
                    Text(
                        move || {
                            let cfg = IslandConfig::parse(room.get().config_str());
                            let ws = cfg.effective_ws_url().unwrap_or_default();
                            let key = island_storage_key(
                                EXTERNAL_ISLAND_APP,
                                Some(EXTERNAL_ISLAND_INSTANCE),
                            );
                            format!("storage_key={key} | effective_ws={ws}")
                        },
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                }
            }
        }
    }
}
