//! Server-hosted 3-tier live room component (`StudioLiveRoomApp`) mounted inside `nativeview-sync-server`'s
//! `UiHostPool` for BOTH:
//! - **Tier 3 (0-JS HTML DSD over HTTP/2)**: streams dirty `LiveSlot` Light DOM chunks while
//!   keeping `LiveInputSlot` (`Form(method: Post, target: "nv-sink")`) completely untouched.
//! - **Tier 2 (Thin `NV02` native clients)**: streams `SceneKeyframe` / `CommandDelta` and handles
//!   upstream `EventBatch` presses directly against the shared `Room::doc`.
//!
//! Uses the exact same `nativeview-sync` keys (`WORKSPACE_TITLE_KEY`, `SHARED_NOTES_KEY`,
//! `SYNC_EDITS_COUNTER_KEY`, `StudioPeerMeta`) and `nativeview_ui::Theme` tokens as Studio WASM.

use nativeview_abi::{FlexAlign, FlexJustify, SurfaceId};
use nativeview_interop::ContrastLevel;
use nativeview_interop::traits::ColorScheme;
use nativeview_style::TypedStyle;
use nativeview_sync_view::{
    LiveInputSlot, LiveSlot, RoomHandle, RoomProvider, use_presence_reader, use_synced_counter,
    use_synced_list, use_synced_state,
};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Form,
    FormSubmitButton, FormSubmitMethod, Input, Separator, ThemeProvider, use_theme,
};
use nativeview_view::{For, Node, ReactiveSurface, Show, Text, View, component, view};

use crate::collab::{
    DEFAULT_WORKSPACE_TITLE, LIVE_ADD_NOTE_PATH, LIVE_UPDATE_TITLE_PATH, SHARED_NOTES_KEY,
    SYNC_EDITS_COUNTER_KEY, StudioPeerMeta, WORKSPACE_TITLE_KEY, peer_tone,
};
use crate::state::StudioConfig;
use crate::theme::studio_theme;

/// Props passed to [`studio_live_room_root`] inside `nativeview-sync-server`'s `UiHostPool`.
#[derive(Clone)]
pub struct StudioLiveRoomProps {
    pub room: RoomHandle,
    pub title_action: String,
    pub note_action: String,
    pub form_target: Option<String>,
}

impl PartialEq for StudioLiveRoomProps {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.room == other.room
            && self.title_action == other.title_action
            && self.note_action == other.note_action
            && self.form_target == other.form_target
    }
}

impl StudioLiveRoomProps {
    pub fn live_dsd(room: RoomHandle) -> Self {
        Self {
            room,
            title_action: LIVE_UPDATE_TITLE_PATH.to_owned(),
            note_action: LIVE_ADD_NOTE_PATH.to_owned(),
            form_target: Some("nv-sink".to_owned()),
        }
    }
}

/// Root component mounted by `UiHostPool` (`HtmlDsdProjection` and `NvWireProjection`).
pub fn studio_live_room_root(props: StudioLiveRoomProps) -> impl View {
    let config = StudioConfig::default();
    let theme = studio_theme(
        &config,
        config.accent,
        Appearance {
            scheme: ColorScheme::Dark,
            contrast: ContrastLevel::Standard,
        },
    );
    let title_action = props.title_action;
    let note_action = props.note_action;
    let form_target = props.form_target;

    RoomProvider::new(props.room, move || {
        view! {
            ThemeProvider(theme: theme) {
                StudioLiveRoomView(
                    title_action: title_action,
                    note_action: note_action,
                    form_target: form_target,
                )
            }
        }
    })
}

/// Constructs a [`ReactiveSurface`] ready for `nativeview-sync-server`'s `UiHostPool` (`ViewUiHostAppFactory`).
pub fn make_studio_live_room_surface(room: RoomHandle) -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, move || {
        studio_live_room_root(StudioLiveRoomProps::live_dsd(room))
    })
}

#[component]
fn StudioLiveRoomView(
    title_action: String,
    note_action: String,
    form_target: Option<String>,
) -> impl View {
    let title = use_synced_state(WORKSPACE_TITLE_KEY, || DEFAULT_WORKSPACE_TITLE.to_owned());
    let notes = use_synced_list::<String>(SHARED_NOTES_KEY);
    let edits = use_synced_counter(SYNC_EDITS_COUNTER_KEY);
    // Critical 0-JS guard: read ONLY `online_count()` and `peers_meta()` (`presence_meta_trigger`).
    // Never read `.cursors()` / `.others()` / `.all()` here so 30 Hz cursor moves trigger 0 chunks.
    let presence = use_presence_reader::<StudioPeerMeta>();

    let page_style = move || {
        let t = use_theme();
        TypedStyle::new()
            .width_pct(100.0)
            .flex_1()
            .flex_col()
            .align_items(FlexAlign::Center)
            .padding(24.0)
            .gap(16.0)
            .font_family(t.typography.ui.family.css())
            .bg(t.surface.canvas)
    };
    let container_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(960.0)
        .flex_col()
        .gap(16.0);
    let make_card_style = move || {
        let t = use_theme();
        TypedStyle::new()
            .width_pct(100.0)
            .flex_col()
            .padding(16.0)
            .gap(12.0)
            .bg(t.surface.base)
            .border(1.0, t.border.default)
            .radius(10.0)
    };
    let row_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .gap(8.0);
    let form_row_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .gap(8.0);
    let submit_btn_style = TypedStyle::new().min_width_px(110.0).height_px(34.0);

    let output_slot = LiveSlot::new("studio-live-output")
        .test_id("dsd-live-output")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0))
        .child(view! {
            Card(
                variant: CardVariant::Outlined,
                padding: 16.0,
                gap: 12.0,
                nv_style: make_card_style,
            ) {
                Node(
                    style: row_style
                        .clone()
                        .flex_wrap(FlexWrap::Wrap)
                        .justify_content(FlexJustify::SpaceBetween),
                ) {
                    Node(
                        style: TypedStyle::new()
                            .flex_1()
                            .min_width_px(0.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Badge(label: "0-JS LIVE DSD", variant: BadgeVariant::Accent)
                        Text(
                            move || (*title.get()).clone(),
                            test_id: "dsd-title-value",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new()
                                    .flex_shrink(1.0)
                                    .min_width_px(0.0)
                                    .text_color(t.text.primary)
                                    .font_size(16.0)
                            },
                        )
                    }
                    Node(
                        style: TypedStyle::new()
                            .flex_shrink(0.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "dsd-online-count",
                            label: move || format!("{} online", presence.online_count()),
                            variant: BadgeVariant::Success,
                        )
                        Badge(
                            test_id: "dsd-edits-count",
                            label: move || format!("{} edits", edits.value()),
                            variant: BadgeVariant::Neutral,
                        )
                    }
                }

                {Show::new(move || !presence.peers_meta().is_empty(), move || {
                    Node::new()
                        .test_id("dsd-peer-roster")
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        )
                        .child(For::new(
                            move || {
                                presence
                                    .peers_meta()
                                    .iter()
                                    .map(|peer| {
                                        let pid = peer.peer_id.0;
                                        let (name, cidx) = match &peer.meta {
                                            Some(m) if !m.name.is_empty() => {
                                                (m.name.clone(), m.color_idx)
                                            }
                                            _ => (format!("Peer-{pid}"), (pid % 5) as u8),
                                        };
                                        (pid, name, cidx)
                                    })
                                    .collect::<Vec<_>>()
                            },
                            |&(pid, _, _)| pid,
                            |row| {
                                Node::new()
                                    .test_id(move || format!("dsd-peer-{}", row.with(|r| r.0)))
                                    .style(move || {
                                        let t = use_theme();
                                        let tone = peer_tone(&t, row.with(|r| r.2));
                                        TypedStyle::new()
                                            .padding_xy(8.0, 3.0)
                                            .bg(tone.solid)
                                            .border(1.0, tone.border)
                                            .radius(999.0)
                                    })
                                    .child(Text(move || row.with(|r| r.1.clone())).style(
                                        move || {
                                            let t = use_theme();
                                            let tone = peer_tone(&t, row.with(|r| r.2));
                                            TypedStyle::new()
                                                .text_color(tone.on_solid)
                                                .font_size(11.0)
                                        },
                                    ))
                            },
                        ))
                })}

                Separator()

                Node(
                    test_id: "dsd-notes-list",
                    style: TypedStyle::new().width_pct(100.0).flex_col().gap(6.0),
                ) {
                    {Show::new(move || notes.is_empty(), || {
                        Text("No shared notes yet.").style(|| {
                            let t = use_theme();
                            TypedStyle::new()
                                .text_color(t.text.secondary)
                                .font_size(12.0)
                        })
                    })
                    .fallback(move || {
                        For::new(
                            move || {
                                notes
                                    .items()
                                    .iter()
                                    .enumerate()
                                    .map(|(idx, item)| (item.id, idx, item.value.clone()))
                                    .collect::<Vec<_>>()
                            },
                            |&(id, _, _)| id,
                            |row| {
                                Node::new()
                                    .test_id(move || format!("dsd-note-{}", row.with(|r| r.1)))
                                    .style(|| {
                                        let t = use_theme();
                                        TypedStyle::new()
                                            .width_pct(100.0)
                                            .padding_xy(10.0, 7.0)
                                            .bg(t.surface.subtle)
                                            .border(1.0, t.border.default)
                                            .radius(6.0)
                                    })
                                    .child(Text(move || row.with(|r| r.2.clone())).style(|| {
                                        let t = use_theme();
                                        TypedStyle::new()
                                            .text_color(t.text.primary)
                                            .font_size(12.0)
                                    }))
                            },
                        )
                    })}
                }

                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::FlexEnd),
                ) {
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: "dsd-thin-bump",
                        on_press: move |()| {
                            let _ = notes.push("Thin NV02 Peer Note".to_owned());
                            edits.increment(1);
                        },
                    ) {
                        Text("Add Thin Peer Note")
                    }
                }
            }
        });

    let submit_btn_style_title = submit_btn_style.clone();
    let input_slot = LiveInputSlot::new("studio-live-forms")
        .test_id("dsd-live-forms")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0))
        .child(view! {
            Card(
                variant: CardVariant::Outlined,
                padding: 16.0,
                gap: 12.0,
                nv_style: make_card_style,
            ) {
                Text(
                    "ZERO-JS LIVE FORMS (HTTP/2 204 -> nv-sink)",
                    style: || {
                        let t = use_theme();
                        TypedStyle::new()
                            .text_color(t.text.secondary)
                            .font_size(11.0)
                    },
                )

                Form(
                    method: FormSubmitMethod::Post,
                    action: title_action,
                    target: form_target.clone(),
                    test_id: "dsd-title-form",
                    nv_style: form_row_style.clone(),
                ) {
                    Node(style: TypedStyle::new().flex_1().min_width_px(0.0)) {
                        Input(
                            name: "title",
                            test_id: "dsd-title-input",
                            placeholder: "Update synced room title (0-JS)...",
                            accessibility_label: "Zero-JS room title",
                        )
                    }
                    FormSubmitButton(
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        test_id: "dsd-title-submit",
                        nv_style: submit_btn_style_title,
                    ) {
                        Text("Update Title")
                    }
                }

                Form(
                    method: FormSubmitMethod::Post,
                    action: note_action,
                    target: form_target,
                    test_id: "dsd-note-form",
                    nv_style: form_row_style,
                ) {
                    Node(style: TypedStyle::new().flex_1().min_width_px(0.0)) {
                        Input(
                            name: "note",
                            test_id: "dsd-note-input",
                            placeholder: "Add synced note (0-JS)...",
                            accessibility_label: "Zero-JS room note",
                        )
                    }
                    FormSubmitButton(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: "dsd-note-submit",
                        nv_style: submit_btn_style,
                    ) {
                        Text("Add Note")
                    }
                }
            }
        });

    view! {
        Node(test_id: "studio-live-room-root", style: page_style) {
            Node(style: container_style) {
                {output_slot}
                {input_slot}
            }
        }
    }
}
