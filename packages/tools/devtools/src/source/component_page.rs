//! DevTools Component Page toggle & surroundings controls, reusing [`WorkbenchPreset`]'s
//! environment model (Light/Dark, High Contrast, Dynamic Type text scale, and Preview width).

use nativeview_abi::{ColorScheme, FlexAlign};
use nativeview_engine::devtools::{
    ComponentInfo, ComponentPageRequest, ComponentPageStatus, ComponentPageSurroundings,
    ComponentQuery, DevToolsRequest, DevToolsResponse, SourceRequest,
};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap};
use nativeview_ui::WorkbenchPreset;
use nativeview_view::{Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;

/// Reactive Component Page overlay & surroundings state embedded in [`super::edit::SourceEditing`].
#[derive(Clone, Copy)]
pub(crate) struct ComponentPageControlState {
    pub(crate) open: LocalSignal<bool>,
    pub(crate) status: LocalSignal<Option<ComponentPageStatus>>,
    pub(crate) surroundings: LocalSignal<ComponentPageSurroundings>,
}

impl ComponentPageControlState {
    pub(crate) fn new() -> Self {
        let initial = surroundings_from_preset(WorkbenchPreset::DESKTOP_LIGHT);
        Self {
            open: LocalSignal::new(false),
            status: LocalSignal::new(None),
            surroundings: LocalSignal::new(initial),
        }
    }
}

/// Projects a [`WorkbenchPreset`] into [`ComponentPageSurroundings`].
pub(crate) fn surroundings_from_preset(preset: WorkbenchPreset) -> ComponentPageSurroundings {
    let p = preset.sanitized();
    ComponentPageSurroundings {
        dark: matches!(p.color_scheme, ColorScheme::Dark),
        high_contrast: p.high_contrast,
        text_scale: p.text_scale,
        preview_width: p.viewport_width,
    }
    .sanitized()
}

/// Converts [`ComponentPageSurroundings`] back into a [`WorkbenchPreset`].
#[allow(dead_code)]
pub(crate) fn preset_from_surroundings(s: ComponentPageSurroundings) -> WorkbenchPreset {
    let s = s.sanitized();
    let mut preset = if s.dark {
        WorkbenchPreset::DESKTOP_DARK
    } else {
        WorkbenchPreset::DESKTOP_LIGHT
    };
    preset.high_contrast = s.high_contrast;
    preset.text_scale = s.text_scale;
    preset.viewport_width = s.preview_width;
    preset.sanitized()
}

impl DevToolsState {
    /// Whether the currently selected node sits inside a component whose Component Page can open.
    pub fn can_open_component_page(&self) -> bool {
        self.has_source()
            && self.detail.with(|d| {
                d.as_ref()
                    .is_some_and(|d| !d.components.is_empty())
            })
    }

    /// Whether the in-app Component Page overlay is currently open.
    pub fn component_page_open(&self) -> bool {
        self.source.component_page.open.get()
    }

    /// Active surroundings applied to the Component Page overlay.
    pub fn component_page_surroundings(&self) -> ComponentPageSurroundings {
        self.source.component_page.surroundings.get()
    }

    /// Latest status returned by the app for the Component Page overlay.
    pub fn component_page_status(&self) -> Option<ComponentPageStatus> {
        self.source.component_page.status.get()
    }

    /// Toggles the in-app Component Page overlay for the currently selected component use.
    pub fn toggle_component_page(&self) {
        if untrack(|| self.source.component_page.open.get()) {
            self.close_component_page();
        } else {
            self.open_component_page();
        }
    }

    /// Opens the in-app Component Page overlay for the currently selected component use.
    pub fn open_component_page(&self) {
        let target = untrack(|| {
            self.detail.with(|d| {
                let d = d.as_ref()?;
                let comp = d.components.last()?;
                Some((d.node_id, comp.name.clone(), comp.defined.clone()))
            })
        });
        let Some((node_id, comp_name, defined)) = target else {
            self.status_error
                .set(Some("Select a node inside a component to open its Component Page".into()));
            return;
        };

        let surroundings = untrack(|| self.source.component_page.surroundings.get());
        if untrack(|| self.has_source()) {
            let query = match defined.clone() {
                Some(place) => ComponentQuery::Place(place),
                None => ComponentQuery::Name(comp_name),
            };
            let state = self.clone();
            let def_for_open = defined.clone();
            self.ask_raw_source(SourceRequest::Component(query), move |resp| {
                let meta = match resp {
                    DevToolsResponse::Component(info) => Some(info),
                    _ => None,
                };
                state.send_open_component_page(Some(node_id), def_for_open, surroundings, meta);
            });
        } else {
            self.send_open_component_page(Some(node_id), defined, surroundings, None);
        }
    }

    fn send_open_component_page(
        &self,
        node_id: Option<u32>,
        defined: Option<nativeview_engine::devtools::SourcePlace>,
        surroundings: ComponentPageSurroundings,
        meta: Option<ComponentInfo>,
    ) {
        match self.request(&DevToolsRequest::SetComponentPage(
            ComponentPageRequest::Open {
                node_id,
                defined,
                surroundings,
                meta,
            },
        )) {
            DevToolsResponse::ComponentPage(status) => {
                self.source.component_page.open.set(status.open);
                self.source.component_page.surroundings.set(status.surroundings);
                self.source.component_page.status.set(Some(status));
                self.status_error.set(None);
            }
            DevToolsResponse::Error { message, .. } => {
                self.status_error.set(Some(message));
            }
            _ => {}
        }
    }

    /// Closes the in-app Component Page overlay if open.
    pub fn close_component_page(&self) {
        match self.request(&DevToolsRequest::SetComponentPage(ComponentPageRequest::Close)) {
            DevToolsResponse::ComponentPage(status) => {
                self.source.component_page.open.set(status.open);
                self.source.component_page.status.set(Some(status));
                self.status_error.set(None);
            }
            DevToolsResponse::Error { message, .. } => {
                self.source.component_page.open.set(false);
                self.status_error.set(Some(message));
            }
            _ => {
                self.source.component_page.open.set(false);
            }
        }
    }

    /// Updates Component Page surroundings without remounting the overlay.
    pub fn set_component_page_surroundings(&self, next: ComponentPageSurroundings) {
        let next = next.sanitized();
        self.source.component_page.surroundings.set(next);
        if untrack(|| self.source.component_page.open.get()) {
            match self.request(&DevToolsRequest::SetComponentPage(
                ComponentPageRequest::UpdateSurroundings(next),
            )) {
                DevToolsResponse::ComponentPage(status) => {
                    self.source.component_page.open.set(status.open);
                    self.source.component_page.status.set(Some(status));
                    self.status_error.set(None);
                }
                DevToolsResponse::Error { message, .. } => {
                    self.status_error.set(Some(message));
                }
                _ => {}
            }
        }
    }

    /// Toggles Light/Dark polarity on the Component Page surroundings.
    pub fn toggle_component_page_dark(&self) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.dark = !s.dark;
        self.set_component_page_surroundings(s);
    }

    /// Toggles WCAG High Contrast on the Component Page surroundings.
    pub fn toggle_component_page_high_contrast(&self) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.high_contrast = !s.high_contrast;
        self.set_component_page_surroundings(s);
    }

    /// Updates Dynamic Type text scale on the Component Page surroundings.
    pub fn set_component_page_text_scale(&self, scale: f32) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.text_scale = scale;
        self.set_component_page_surroundings(s);
    }

    /// Updates preview width in logical dp on the Component Page surroundings.
    pub fn set_component_page_preview_width(&self, width: f32) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.preview_width = width;
        self.set_component_page_surroundings(s);
    }
}

/// Surroundings control strip shown in the DevTools Source pane while the Component Page is open.
pub(crate) fn component_page_controls_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let (open, state) = (state.clone(), state.clone());
    Show::new(
        move || open.component_page_open(),
        move || {
            let s_info = state.clone();
            let s_dark_on = state.clone();
            let s_dark_click = state.clone();
            let s_hc_on = state.clone();
            let s_hc_click = state.clone();
            let s_sc100_on = state.clone();
            let s_sc100_click = state.clone();
            let s_sc125_on = state.clone();
            let s_sc125_click = state.clone();
            let s_sc150_on = state.clone();
            let s_sc150_click = state.clone();
            let s_w390_on = state.clone();
            let s_w390_click = state.clone();
            let s_w640_on = state.clone();
            let s_w640_click = state.clone();
            let s_w960_on = state.clone();
            let s_w960_click = state.clone();

            Node::new()
                .test_id("nv-dt-component-page-controls")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_col()
                        .gap(6.0)
                        .padding(8.0)
                        .border_radius(5.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_elevated)
                })
                .child(
                    Node::new()
                        .test_id("nv-dt-component-page-summary")
                        .style(move || {
                            TypedStyle::new()
                                .font_size(10.5)
                                .text_color(pal().text_muted)
                        })
                        .child(Text(move || {
                            match s_info.component_page_status() {
                                Some(st) if !st.missing_inputs.is_empty() => format!(
                                    "{} · data-only (non-repeatable: {})",
                                    st.component.as_deref().unwrap_or("Component"),
                                    st.missing_inputs.join(", ")
                                ),
                                Some(st) => format!(
                                    "{} · {} active · {} axes",
                                    st.component.as_deref().unwrap_or("Component"),
                                    st.active_uses,
                                    st.axes.len()
                                ),
                                None => "Component Page open".to_owned(),
                            }
                        })),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(4.0),
                        )
                        .child(chip(
                            pal,
                            "nv-dt-cp-dark",
                            "Dark",
                            move || s_dark_on.component_page_surroundings().dark,
                            move || s_dark_click.toggle_component_page_dark(),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-hc",
                            "High Contrast",
                            move || s_hc_on.component_page_surroundings().high_contrast,
                            move || s_hc_click.toggle_component_page_high_contrast(),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-100",
                            "1.0x",
                            move || (s_sc100_on.component_page_surroundings().text_scale - 1.0).abs() < 0.05,
                            move || s_sc100_click.set_component_page_text_scale(1.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-125",
                            "1.25x",
                            move || (s_sc125_on.component_page_surroundings().text_scale - 1.25).abs() < 0.05,
                            move || s_sc125_click.set_component_page_text_scale(1.25),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-150",
                            "1.5x",
                            move || (s_sc150_on.component_page_surroundings().text_scale - 1.5).abs() < 0.05,
                            move || s_sc150_click.set_component_page_text_scale(1.5),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-390",
                            "390px",
                            move || (s_w390_on.component_page_surroundings().preview_width - 390.0).abs() < 10.0,
                            move || s_w390_click.set_component_page_preview_width(390.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-640",
                            "640px",
                            move || (s_w640_on.component_page_surroundings().preview_width - 640.0).abs() < 10.0,
                            move || s_w640_click.set_component_page_preview_width(640.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-960",
                            "960px",
                            move || (s_w960_on.component_page_surroundings().preview_width - 960.0).abs() < 10.0,
                            move || s_w960_click.set_component_page_preview_width(960.0),
                        )),
                )
        },
    )
}

fn chip<P: Fn() -> DevToolsPalette + Copy + 'static>(
    pal: P,
    test_id: &'static str,
    label: &'static str,
    active: impl Fn() -> bool + 'static,
    on_press: impl Fn() + Clone + 'static,
) -> impl View {
    let node = Node::new().test_id(test_id).style(move || {
        let p = pal();
        let on = active();
        TypedStyle::new()
            .cursor(CursorKind::Pointer)
            .padding_xy(6.0, 2.0)
            .border_radius(4.0)
            .border_width(1.0)
            .border_color(if on { p.accent } else { p.border })
            .bg(if on { p.accent } else { p.bg_subtle })
            .font_size(10.0)
            .font_weight(if on { 600 } else { 400 })
            .text_color(if on { p.accent_fg } else { p.text })
    });
    pressable(node, AriaRole::Button, label, on_press).child(Text(label))
}
