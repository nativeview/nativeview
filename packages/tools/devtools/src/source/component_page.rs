//! DevTools Component Page toggle, ancestor component stack switcher, and surroundings controls
//! (Auto/Light/Dark polarity, High Contrast, Dynamic Type text scale, Preview width, and
//! opt-in Interactive mode).

use nativeview_abi::FlexAlign;
use nativeview_engine::devtools::{
    ComponentInfo, ComponentPageRequest, ComponentPageStatus, ComponentPageSurroundings,
    ComponentQuery, ComponentUse, DevToolsRequest, DevToolsResponse, SourceRequest,
};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap};
use nativeview_view::{For, Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;

/// Internal primitive/provider wrappers skipped when choosing the default component target in an
/// ancestor stack (e.g. `App > Button > Pressable > Pressable` defaults to `Button`, while still
/// letting the user pick any entry from the stack switcher).
const INTERNAL_WRAPPER_COMPONENTS: &[&str] = &[
    "Pressable",
    "FocusScope",
    "Portal",
    "Overlay",
    "ThemeProvider",
    "UiProvider",
    "ScopedTheme",
    "TraitScope",
    "RecipeThemeProvider",
    "PresentationPolicyProvider",
];

/// Chooses the default component index in `components` (outermost-first stack): walks inward-out
/// skipping internal low-level wrappers so clicking a `Button` opens `Button` rather than
/// `Pressable`, falling back to the innermost entry when every component is a wrapper.
pub(crate) fn default_component_index(components: &[ComponentUse]) -> Option<usize> {
    if components.is_empty() {
        return None;
    }
    components
        .iter()
        .rposition(|c| !INTERNAL_WRAPPER_COMPONENTS.contains(&c.name.as_str()))
        .or_else(|| Some(components.len() - 1))
}

/// Reactive Component Page overlay & surroundings state embedded in [`super::edit::SourceEditing`].
#[derive(Clone, Copy)]
pub(crate) struct ComponentPageControlState {
    pub(crate) open: LocalSignal<bool>,
    pub(crate) status: LocalSignal<Option<ComponentPageStatus>>,
    pub(crate) surroundings: LocalSignal<ComponentPageSurroundings>,
    pub(crate) selected_target_idx: LocalSignal<Option<usize>>,
}

impl ComponentPageControlState {
    pub(crate) fn new() -> Self {
        Self {
            open: LocalSignal::new(false),
            status: LocalSignal::new(None),
            surroundings: LocalSignal::new(ComponentPageSurroundings::default()),
            selected_target_idx: LocalSignal::new(None),
        }
    }
}

impl DevToolsState {
    /// Whether the currently selected node sits inside a component whose Component Page can open.
    pub fn can_open_component_page(&self) -> bool {
        self.has_source()
            && self
                .detail
                .with(|d| d.as_ref().is_some_and(|d| !d.components.is_empty()))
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

    /// Index into `detail.components` currently targeted by the Component Page controls.
    pub fn selected_component_page_target_index(&self) -> Option<usize> {
        let explicit = self.source.component_page.selected_target_idx.get();
        self.detail.with(|d| {
            let comps = &d.as_ref()?.components;
            explicit
                .filter(|&i| i < comps.len())
                .or_else(|| default_component_index(comps))
        })
    }

    /// Queries the app's live Component Page status so in-app closes (Escape / Close button) or
    /// interactive toggles reflect in DevTools immediately.
    pub fn sync_component_page_status(&self) -> bool {
        if let DevToolsResponse::ComponentPage(status) = self.request(
            &DevToolsRequest::SetComponentPage(ComponentPageRequest::Status),
        ) {
            self.source.component_page.open.set(status.open);
            self.source.component_page.surroundings.set(status.surroundings);
            self.source.component_page.status.set(Some(status.clone()));
            return status.open;
        }
        untrack(|| self.source.component_page.open.get())
    }

    /// Called after node selection changes in DevTools: keeps the Component Page synced with
    /// in-app close state, switches to the newly selected node's default component if open, or
    /// closes cleanly when selecting a node outside any component.
    pub(crate) fn on_selection_changed_for_component_page(&self) {
        self.source.component_page.selected_target_idx.set(None);
        if !untrack(|| self.source.component_page.open.get()) {
            return;
        }
        if !self.sync_component_page_status() {
            return;
        }
        let has_comp = untrack(|| {
            self.detail
                .with(|d| d.as_ref().is_some_and(|d| !d.components.is_empty()))
        });
        if has_comp {
            self.open_component_page();
        } else {
            self.close_component_page();
        }
    }

    /// Picks a specific ancestor index from `detail.components` (`0` = outermost) and switches
    /// the Component Page to it immediately when open.
    pub fn select_component_page_target(&self, index: usize) {
        self.source.component_page.selected_target_idx.set(Some(index));
        if untrack(|| self.source.component_page.open.get()) {
            self.open_component_page();
        }
    }

    /// Toggles the in-app Component Page overlay for the targeted component in the selected stack.
    pub fn toggle_component_page(&self) {
        let live_open = if untrack(|| self.source.component_page.open.get()) {
            self.sync_component_page_status()
        } else {
            false
        };
        if live_open {
            self.close_component_page();
        } else {
            self.open_component_page();
        }
    }

    /// Opens the in-app Component Page overlay for the targeted component in the selected stack.
    pub fn open_component_page(&self) {
        let target = untrack(|| {
            let explicit = self.source.component_page.selected_target_idx.get();
            self.detail.with(|d| {
                let d = d.as_ref()?;
                let idx = explicit
                    .filter(|&i| i < d.components.len())
                    .or_else(|| default_component_index(&d.components))?;
                let comp = d.components.get(idx)?;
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

    /// Sets Light/Dark/Auto polarity on the Component Page (`None` = inherit app polarity).
    pub fn set_component_page_dark(&self, dark: Option<bool>) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.dark = dark;
        self.set_component_page_surroundings(s);
    }

    /// Toggles Dark mode on/off (between `Some(true)` and `None` inherit).
    pub fn toggle_component_page_dark(&self) {
        let cur = untrack(|| self.source.component_page.surroundings.get().dark);
        self.set_component_page_dark(if cur == Some(true) { None } else { Some(true) });
    }

    /// Toggles WCAG High Contrast on the Component Page surroundings.
    pub fn toggle_component_page_high_contrast(&self) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.high_contrast = if s.high_contrast == Some(true) {
            None
        } else {
            Some(true)
        };
        self.set_component_page_surroundings(s);
    }

    /// Updates Dynamic Type text scale on the Component Page surroundings (`Some(scale)`).
    pub fn set_component_page_text_scale(&self, scale: f32) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.text_scale = Some(scale);
        self.set_component_page_surroundings(s);
    }

    /// Updates preview width in logical dp on the Component Page surroundings (`Some(width)`).
    pub fn set_component_page_preview_width(&self, width: f32) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.preview_width = Some(width);
        self.set_component_page_surroundings(s);
    }

    /// Toggles whether preview cells on the Component Page accept pointer clicks.
    pub fn toggle_component_page_interactive(&self) {
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        s.interactive = !s.interactive;
        self.set_component_page_surroundings(s);
    }

    /// Resets all surroundings overrides back to inheriting the live app's environment.
    pub fn reset_component_page_surroundings(&self) {
        self.set_component_page_surroundings(ComponentPageSurroundings::default());
    }
}

/// Surroundings control strip and ancestor component stack switcher shown in the DevTools Source
/// pane while the Component Page is open.
pub(crate) fn component_page_controls_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let (open, state) = (state.clone(), state.clone());
    Show::new(
        move || open.component_page_open(),
        move || {
            let s_info = state.clone();
            let s_stack = state.clone();
            let s_auto_on = state.clone();
            let s_auto_click = state.clone();
            let s_light_on = state.clone();
            let s_light_click = state.clone();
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
            let s_int_on = state.clone();
            let s_int_click = state.clone();
            let s_reset_click = state.clone();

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
                        .child(Text(move || match s_info.component_page_status() {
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
                        })),
                )
                .child(component_stack_switcher(&s_stack, pal))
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
                            "nv-dt-cp-auto",
                            "Auto",
                            move || s_auto_on.component_page_surroundings().dark.is_none(),
                            move || s_auto_click.set_component_page_dark(None),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-light",
                            "Light",
                            move || s_light_on.component_page_surroundings().dark == Some(false),
                            move || s_light_click.set_component_page_dark(Some(false)),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-dark",
                            "Dark",
                            move || s_dark_on.component_page_surroundings().dark == Some(true),
                            move || s_dark_click.toggle_component_page_dark(),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-hc",
                            "High Contrast",
                            move || s_hc_on.component_page_surroundings().high_contrast == Some(true),
                            move || s_hc_click.toggle_component_page_high_contrast(),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-100",
                            "1.0x",
                            move || {
                                s_sc100_on
                                    .component_page_surroundings()
                                    .text_scale
                                    .is_some_and(|v| (v - 1.0).abs() < 0.05)
                            },
                            move || s_sc100_click.set_component_page_text_scale(1.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-125",
                            "1.25x",
                            move || {
                                s_sc125_on
                                    .component_page_surroundings()
                                    .text_scale
                                    .is_some_and(|v| (v - 1.25).abs() < 0.05)
                            },
                            move || s_sc125_click.set_component_page_text_scale(1.25),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-150",
                            "1.5x",
                            move || {
                                s_sc150_on
                                    .component_page_surroundings()
                                    .text_scale
                                    .is_some_and(|v| (v - 1.5).abs() < 0.05)
                            },
                            move || s_sc150_click.set_component_page_text_scale(1.5),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-390",
                            "390px",
                            move || {
                                s_w390_on
                                    .component_page_surroundings()
                                    .preview_width
                                    .is_some_and(|v| (v - 390.0).abs() < 10.0)
                            },
                            move || s_w390_click.set_component_page_preview_width(390.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-640",
                            "640px",
                            move || {
                                s_w640_on
                                    .component_page_surroundings()
                                    .preview_width
                                    .is_some_and(|v| (v - 640.0).abs() < 10.0)
                            },
                            move || s_w640_click.set_component_page_preview_width(640.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-960",
                            "960px",
                            move || {
                                s_w960_on
                                    .component_page_surroundings()
                                    .preview_width
                                    .is_some_and(|v| (v - 960.0).abs() < 10.0)
                            },
                            move || s_w960_click.set_component_page_preview_width(960.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-interactive",
                            "Interactive",
                            move || s_int_on.component_page_surroundings().interactive,
                            move || s_int_click.toggle_component_page_interactive(),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-reset",
                            "Reset",
                            || false,
                            move || s_reset_click.reset_component_page_surroundings(),
                        )),
                )
        },
    )
}

fn component_stack_switcher<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let has_many = state.clone();
    let list_state = state.clone();
    let click_state = state.clone();
    Show::new(
        move || {
            has_many
                .detail
                .with(|d| d.as_ref().is_some_and(|d| d.components.len() > 1))
        },
        move || {
            let ls = list_state.clone();
            let cs = click_state.clone();
            Node::new()
                .test_id("nv-dt-cp-stack")
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                )
                .child(For::new(
                    move || {
                        ls.detail.with(|d| {
                            d.as_ref()
                                .map(|d| {
                                    d.components
                                        .iter()
                                        .enumerate()
                                        .map(|(i, c)| (i, c.name.clone()))
                                        .collect::<Vec<_>>()
                                })
                                .unwrap_or_default()
                        })
                    },
                    |(i, name)| format!("{i}:{name}"),
                    move |item| {
                        let (idx, name) = untrack(|| item.get());
                        let sel_on = cs.clone();
                        let sel_click = cs.clone();
                        let tid = format!("nv-dt-cp-target-{idx}");
                        let node = Node::new().test_id(tid).style(move || {
                            let p = pal();
                            let on = sel_on.selected_component_page_target_index() == Some(idx);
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
                        pressable(node, AriaRole::Button, name.clone(), move || {
                            sel_click.select_component_page_target(idx);
                        })
                        .child(Text(name))
                    },
                ))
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
