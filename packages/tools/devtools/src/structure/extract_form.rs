//! Inline Extract Component form with live PascalCase validation, Tier-2 build lock, and
//! draft-preserving inline compiler error display.

use nativeview_abi::{FlexAlign, InteractionEvent, key_names};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_ui::Input;
use nativeview_view::{Node, Show, Text, View, view};

use super::matching::is_valid_component_name;
use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;

impl DevToolsState {
    pub(crate) fn set_extract_draft(&self, text: String) {
        let Some(mut form) = untrack(|| self.source.structure.extract_form.get()) else {
            return;
        };
        if form.submitting {
            return;
        }
        form.error = if text.trim().is_empty() {
            None
        } else {
            is_valid_component_name(&text).err().map(str::to_owned)
        };
        form.draft = text;
        self.source.structure.extract_form.set(Some(form));
    }

    pub(crate) fn submit_extract_form(&self, submitted: Option<&str>) {
        let Some(form) = untrack(|| self.source.structure.extract_form.get()) else {
            return;
        };
        if form.submitting {
            return;
        }
        let name = submitted
            .map(str::to_owned)
            .unwrap_or_else(|| form.draft.clone());
        self.extract_component(form.target_place, name);
    }

    pub(crate) fn cancel_extract_form(&self) {
        let submitting = untrack(|| {
            self.source
                .structure
                .extract_form
                .with(|f| f.as_ref().is_some_and(|s| s.submitting))
        });
        if !submitting {
            self.source.structure.extract_form.set(None);
        }
    }
}

/// Renders the inline Extract Component card when open inside the Elements tree pane.
pub(crate) fn extract_form_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let s_open = state.clone();
    Show::new(
        move || s_open.source.structure.extract_form.with(Option::is_some),
        move || {
            let s_val = state.clone();
            let s_gen = state.clone();
            let s_focus_gen = state.clone();
            let s_dis = state.clone();
            let s_chg = state.clone();
            let s_sub = state.clone();
            let s_esc = state.clone();
            let s_btn_sub_ok = state.clone();
            let s_btn_sub_go = state.clone();
            let s_btn_can_ok = state.clone();
            let s_btn_can_go = state.clone();
            let s_pend_show = state.clone();
            let s_pend_txt = state.clone();
            let s_err_show = state.clone();
            let s_err_txt = state.clone();

            Node::new()
                .test_id("nv-dt-extract-form")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_col()
                        .flex_shrink(0.0)
                        .gap(6.0)
                        .padding(8.0)
                        .bg(p.bg_subtle)
                        .border_bottom_width(1.0)
                        .border_bottom_color(p.border)
                })
                .child(
                    Node::new()
                        .style(move || {
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(600)
                                .text_color(pal().text)
                        })
                        .child(Text("Extract component")),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                                .on_key(InteractionEvent::KeyDown, move |cx| {
                                    if !cx.event().is_composing()
                                        && cx.event().key() == key_names::ESCAPE
                                    {
                                        cx.prevent_default();
                                        cx.stop_propagation();
                                        s_esc.cancel_extract_form();
                                    }
                                })
                                .child(view! {
                                    Input(
                                        test_id: "nv-dt-extract-input",
                                        placeholder: "Component name (e.g. HeroCard)",
                                        accessibility_label: "Extracted component name",
                                        autofocus: true,
                                        focus_request_gen: move || {
                                            s_focus_gen.source.structure.extract_form.with(|f| {
                                                f.as_ref().map_or(0, |s| s.generation)
                                            })
                                        },
                                        disabled: move || {
                                            s_dis.source.structure.extract_form.with(|f| {
                                                f.as_ref().is_some_and(|s| s.submitting)
                                            })
                                        },
                                        value: move || {
                                            s_val.source.structure.extract_form.with(|f| {
                                                f.as_ref().map_or_else(String::new, |s| s.draft.clone())
                                            })
                                        },
                                        value_gen: move || {
                                            s_gen.source.structure.extract_form.with(|f| {
                                                f.as_ref().map_or(0, |s| s.generation)
                                            })
                                        },
                                        on_change: move |text: String| s_chg.set_extract_draft(text),
                                        on_submit: move |text: String| s_sub.submit_extract_form(Some(&text)),
                                    )
                                }),
                        )
                        .child(Show::new(
                            move || {
                                s_btn_sub_ok.source.structure.extract_form.with(|f| {
                                    f.as_ref().is_some_and(|s| !s.submitting)
                                })
                            },
                            move || {
                                let st_go = s_btn_sub_go.clone();
                                let st_ready = s_btn_sub_go.clone();
                                let btn = Node::new()
                                    .test_id("nv-dt-extract-submit")
                                    .style(move || {
                                        let p = pal();
                                        let ready = st_ready.source.structure.extract_form.with(|f| {
                                            f.as_ref().is_some_and(|s| {
                                                !s.draft.trim().is_empty() && s.error.is_none()
                                            })
                                        });
                                        let base = TypedStyle::new()
                                            .cursor(CursorKind::Pointer)
                                            .padding_xy(8.0, 3.0)
                                            .border_radius(4.0)
                                            .border_width(1.0)
                                            .border_color(if ready { p.accent } else { p.border })
                                            .bg(if ready { p.accent } else { p.bg_elevated })
                                            .font_size(10.5)
                                            .font_weight(600)
                                            .text_color(if ready { p.accent_fg } else { p.text_muted });
                                        if ready { base } else { base.opacity(0.6) }
                                    });
                                pressable(btn, AriaRole::Button, "Extract component", move || {
                                    st_go.submit_extract_form(None);
                                })
                                .child(Text("Extract"))
                            },
                        ))
                        .child(Show::new(
                            move || {
                                s_btn_can_ok.source.structure.extract_form.with(|f| {
                                    f.as_ref().is_some_and(|s| !s.submitting)
                                })
                            },
                            move || {
                                let st_go = s_btn_can_go.clone();
                                let btn = Node::new()
                                    .test_id("nv-dt-extract-cancel")
                                    .style(move || {
                                        let p = pal();
                                        TypedStyle::new()
                                            .cursor(CursorKind::Pointer)
                                            .padding_xy(7.0, 3.0)
                                            .border_radius(4.0)
                                            .border_width(1.0)
                                            .border_color(p.border)
                                            .bg(p.bg_elevated)
                                            .font_size(10.5)
                                            .text_color(p.text)
                                    });
                                pressable(btn, AriaRole::Button, "Cancel extract", move || {
                                    st_go.cancel_extract_form();
                                })
                                .child(Text("Cancel"))
                            },
                        )),
                )
                .child(Show::new(
                    move || {
                        s_pend_show
                            .source
                            .structure
                            .extract_form
                            .with(|f| f.as_ref().is_some_and(|s| s.submitting))
                    },
                    move || {
                        let st = s_pend_txt.clone();
                        Node::new()
                            .test_id("nv-dt-extract-pending")
                            .style(move || {
                                TypedStyle::new().font_size(10.5).text_color(pal().text_muted)
                            })
                            .child(Text(move || {
                                let name = st.source.structure.extract_form.with(|f| {
                                    f.as_ref().map_or_else(String::new, |s| s.draft.clone())
                                });
                                format!("Extracting & building {name}\u{2026}")
                            }))
                    },
                ))
                .child(Show::new(
                    move || {
                        s_err_show
                            .source
                            .structure
                            .extract_form
                            .with(|f| f.as_ref().is_some_and(|s| s.error.is_some()))
                    },
                    move || {
                        let st = s_err_txt.clone();
                        Node::new()
                            .test_id("nv-dt-extract-error")
                            .style(move || TypedStyle::new().font_size(10.5).text_color(pal().error))
                            .child(Text(move || {
                                st.source.structure.extract_form.with(|f| {
                                    f.as_ref()
                                        .and_then(|s| s.error.clone())
                                        .unwrap_or_default()
                                })
                            }))
                    },
                ))
        },
    )
}
