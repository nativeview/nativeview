//! Server-hosted 3-tier live room component (`StudioLiveRoomApp`) mounted inside `nativeview-sync-server`'s
//! `UiHostPool` for BOTH:
//! - **Tier 3 (0-JS HTML DSD over HTTP/2)**: streams dirty `<LiveSlot>` Light DOM chunks while
//!   keeping `<LiveInputSlot>` (`<Form method="post" target="nv-sink">`) completely untouched.
//! - **Tier 2 (Thin `NV02` native clients)**: streams `SceneKeyframe` / `CommandDelta` and handles
//!   upstream `EventBatch` presses directly against the shared `Room::doc`.
//!
//! Uses the exact same `nativeview-sync` keys (`WORKSPACE_TITLE_KEY`, `SHARED_NOTES_KEY`,
//! `SYNC_EDITS_COUNTER_KEY`, `StudioPeerMeta`) and `nativeview_ui::Theme` tokens as Studio WASM.

use dioxus_core::Element;
use nativeview_abi::SurfaceId;
use nativeview_dioxus::DioxusSurface;
use nativeview_dioxus::prelude::*;
use nativeview_interop::ContrastLevel;
use nativeview_interop::traits::ColorScheme;
use nativeview_sync_dioxus::{
    LiveInputSlot, LiveSlot, RoomHandle, RoomProvider, use_presence_reader, use_synced_counter,
    use_synced_list, use_synced_state,
};
use nativeview_ui::{
    Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Form,
    FormSubmitMethod, FormSubmitButton, Input, Separator, ThemeProvider, use_theme,
};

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
pub fn studio_live_room_root(props: StudioLiveRoomProps) -> Element {
    let config = StudioConfig::default();
    let theme = studio_theme(
        &config,
        config.accent,
        Appearance {
            scheme: ColorScheme::Dark,
            contrast: ContrastLevel::Standard,
        },
    );

    rsx! {
        RoomProvider {
            room: props.room,
            ThemeProvider {
                theme,
                StudioLiveRoomView {
                    title_action: props.title_action,
                    note_action: props.note_action,
                    form_target: props.form_target,
                }
            }
        }
    }
}

/// Constructs a `DioxusSurface` ready for `nativeview-sync-server`'s `UiHostPool` (`UiHostAppFactory`).
pub fn make_studio_live_room_surface(room: RoomHandle) -> DioxusSurface {
    DioxusSurface::new_with_props(
        SurfaceId::ROOT,
        studio_live_room_root,
        StudioLiveRoomProps::live_dsd(room),
    )
}

#[component]
fn StudioLiveRoomView(
    title_action: String,
    note_action: String,
    form_target: Option<String>,
) -> Element {
    let t = use_theme();
    let title = use_synced_state(WORKSPACE_TITLE_KEY, || DEFAULT_WORKSPACE_TITLE.to_owned());
    let notes = use_synced_list::<String>(SHARED_NOTES_KEY);
    let edits = use_synced_counter(SYNC_EDITS_COUNTER_KEY);
    // Critical 0-JS guard: read ONLY `online_count()` and `peers_meta()` (`presence_meta_signal`).
    // Never read `.cursors()` / `.others()` / `.all()` here so 30 Hz cursor moves trigger 0 chunks.
    let presence = use_presence_reader::<StudioPeerMeta>();

    let current_title = title.get();
    let note_items = notes.items();
    let edit_count = edits.value();
    let online_count = presence.online_count();
    let peers_meta = presence.peers_meta();

    let page_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_1()
        .flex_col()
        .align_items(FlexAlign::Center)
        .padding(24.0)
        .gap(16.0)
        .font_family(t.typography.ui.family.css())
        .bg(t.surface.canvas);
    let container_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(960.0)
        .flex_col()
        .gap(16.0);
    let card_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_col()
        .padding(16.0)
        .gap(12.0)
        .bg(t.surface.base)
        .border(1.0, t.border.default)
        .radius(10.0);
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

    let notes_for_bump = notes;
    let edits_for_bump = edits;

    rsx! {
        view {
            test_id: "studio-live-room-root",
            nv_style: page_style,

            view {
                nv_style: container_style,

                LiveSlot {
                    id: "studio-live-output".to_owned(),
                    test_id: Some("dsd-live-output".into()),
                    nv_style: Some(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0)),

                    Card {
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        nv_style: Some(card_style.clone()),

                        view {
                            nv_style: row_style
                                .clone()
                                .flex_wrap(FlexWrap::Wrap)
                                .justify_content(FlexJustify::SpaceBetween),
                            view {
                                nv_style: TypedStyle::new()
                                    .flex_1()
                                    .min_width_px(0.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0),
                                Badge {
                                    label: "0-JS LIVE DSD".to_owned(),
                                    variant: BadgeVariant::Accent,
                                }
                                text {
                                    test_id: "dsd-title-value",
                                    nv_style: TypedStyle::new()
                                        .flex_shrink(1.0)
                                        .min_width_px(0.0)
                                        .text_color(t.text.primary)
                                        .font_size(16.0),
                                    "{current_title}"
                                }
                            }
                            view {
                                nv_style: TypedStyle::new()
                                    .flex_shrink(0.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(6.0),
                                Badge {
                                    test_id: Some("dsd-online-count".into()),
                                    label: format!("{online_count} online"),
                                    variant: BadgeVariant::Success,
                                }
                                Badge {
                                    test_id: Some("dsd-edits-count".into()),
                                    label: format!("{edit_count} edits"),
                                    variant: BadgeVariant::Neutral,
                                }
                            }
                        }

                        if !peers_meta.is_empty() {
                            view {
                                test_id: "dsd-peer-roster",
                                nv_style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(6.0),
                                for peer in peers_meta.iter() {
                                    {
                                        let pid = peer.peer_id.0;
                                        let (name, cidx) = match &peer.meta {
                                            Some(m) if !m.name.is_empty() => (m.name.clone(), m.color_idx),
                                            _ => (format!("Peer-{pid}"), (pid % 5) as u8),
                                        };
                                        let tone = peer_tone(&t, cidx);
                                        rsx! {
                                            view {
                                                key: "dsd-peer-{pid}",
                                                test_id: "dsd-peer-{pid}",
                                                nv_style: TypedStyle::new()
                                                    .padding_xy(8.0, 3.0)
                                                    .bg(tone.solid)
                                                    .border(1.0, tone.border)
                                                    .radius(999.0),
                                                text {
                                                    nv_style: TypedStyle::new().text_color(tone.on_solid).font_size(11.0),
                                                    "{name}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        Separator {}

                        view {
                            test_id: "dsd-notes-list",
                            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(6.0),
                            if note_items.is_empty() {
                                text {
                                    nv_style: TypedStyle::new().text_color(t.text.secondary).font_size(12.0),
                                    "No shared notes yet."
                                }
                            } else {
                                for (idx, item) in note_items.iter().enumerate() {
                                    view {
                                        key: "dsd-note-{item.id:?}",
                                        test_id: "dsd-note-{idx}",
                                        nv_style: TypedStyle::new()
                                            .width_pct(100.0)
                                            .padding_xy(10.0, 7.0)
                                            .bg(t.surface.subtle)
                                            .border(1.0, t.border.default)
                                            .radius(6.0),
                                        text {
                                            nv_style: TypedStyle::new().text_color(t.text.primary).font_size(12.0),
                                            "{item.value}"
                                        }
                                    }
                                }
                            }
                        }

                        view {
                            nv_style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::FlexEnd),
                            Button {
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                test_id: Some("dsd-thin-bump".into()),
                                on_press: move |_| {
                                    let _ = notes_for_bump.push("Thin NV02 Peer Note".to_owned());
                                    edits_for_bump.increment(1);
                                },
                                "Add Thin Peer Note"
                            }
                        }
                    }
                }

                LiveInputSlot {
                    id: "studio-live-forms".to_owned(),
                    test_id: Some("dsd-live-forms".into()),
                    nv_style: Some(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0)),

                    Card {
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        nv_style: Some(card_style),

                        text {
                            nv_style: TypedStyle::new().text_color(t.text.secondary).font_size(11.0),
                            "ZERO-JS LIVE FORMS (HTTP/2 204 -> nv-sink)"
                        }

                        Form {
                            method: FormSubmitMethod::Post,
                            action: Some(title_action),
                            target: form_target.clone(),
                            test_id: Some("dsd-title-form".into()),
                            nv_style: Some(form_row_style.clone()),
                            view {
                                nv_style: TypedStyle::new().flex_1().min_width_px(0.0),
                                Input {
                                    name: Some("title".into()),
                                    test_id: Some("dsd-title-input".into()),
                                    placeholder: Some("Update synced room title (0-JS)...".into()),
                                    accessibility_label: Some("Zero-JS room title".into()),
                                }
                            }
                            FormSubmitButton {
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Sm,
                                test_id: Some("dsd-title-submit".into()),
                                nv_style: Some(submit_btn_style.clone()),
                                "Update Title"
                            }
                        }

                        Form {
                            method: FormSubmitMethod::Post,
                            action: Some(note_action),
                            target: form_target,
                            test_id: Some("dsd-note-form".into()),
                            nv_style: Some(form_row_style),
                            view {
                                nv_style: TypedStyle::new().flex_1().min_width_px(0.0),
                                Input {
                                    name: Some("note".into()),
                                    test_id: Some("dsd-note-input".into()),
                                    placeholder: Some("Add synced note (0-JS)...".into()),
                                    accessibility_label: Some("Zero-JS room note".into()),
                                }
                            }
                            FormSubmitButton {
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                test_id: Some("dsd-note-submit".into()),
                                nv_style: Some(submit_btn_style),
                                "Add Note"
                            }
                        }
                    }
                }
            }
        }
    }
}
