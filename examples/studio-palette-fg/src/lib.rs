//! Studio `Cmd+K` command palette (`examples/studio-workspace/src/ui_palette.rs`) ported to the
//! fine-grained runtime, bound to the real `WorkspaceState` and its palette logic (fuzzy filter,
//! keyboard navigation, execution). Only the view function changes.
//!
//! Porting pattern: the Dioxus version re-renders the whole panel from an
//! `Arc<Mutex<WorkspaceState>>` + `version` signal and diffs the VDOM. Here the store is one
//! signal; memos project exactly what the view reads, so a keystroke updates the input value,
//! the match count and the rows whose content or selection changed, nothing else.

use nve_reactive::{memo, view, Memo, Signal, View};
use nve_studio_workspace::state::WorkspaceState;
use nve_studio_workspace::theme::{
    card_border, control_border, LayoutMetrics, BORDER_DEFAULT, CARD_ALT_BG, CARD_BG, CONTROL_BG, PANEL_BG, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use nve_studio_workspace::ui_palette::{dispatch_keydown, filter_palette_items, CommandPaletteItem, MAX_VISIBLE_PALETTE_ITEMS};

pub const SOURCE_FILE: &str = file!();

/// Projections of the store the palette reads (each one cuts propagation on `==`).
#[derive(Clone, Copy)]
struct Palette {
    query: Memo<String>,
    visible: Memo<Vec<CommandPaletteItem>>,
    total: Memo<usize>,
    selected: Memo<usize>,
    accent: Memo<&'static str>,
    tint: Memo<&'static str>,
    xray: Memo<bool>,
    card_radius: Memo<u32>,
    pill_radius: Memo<u32>,
    button_radius: Memo<u32>,
}

impl Palette {
    fn new(state: Signal<WorkspaceState>) -> Self {
        let matches = memo(move || state.with(filter_palette_items));
        let visible = memo(move || matches.with(|m| m[..m.len().min(MAX_VISIBLE_PALETTE_ITEMS)].to_vec()));
        let metrics = move || state.with(|s| LayoutMetrics::from_studio(&s.current.studio));
        Palette {
            query: memo(move || state.with(|s| s.palette.query.clone())),
            visible,
            total: memo(move || matches.with(Vec::len)),
            selected: memo(move || {
                let n = visible.with(Vec::len);
                state.with(|s| if n == 0 { 0 } else { s.palette.selected.min(n - 1) })
            }),
            accent: memo(move || state.with(|s| s.current.studio.accent.hex())),
            tint: memo(move || state.with(|s| s.current.studio.accent.tint_bg())),
            xray: memo(move || state.with(|s| s.current.studio.xray)),
            card_radius: memo(move || metrics().card_radius),
            pill_radius: memo(move || metrics().pill_radius),
            button_radius: memo(move || metrics().button_radius),
        }
    }
}

/// The palette panel (shown by the parent while `state.palette.open`).
pub fn command_palette(state: Signal<WorkspaceState>) -> View {
    let p = Palette::new(state);
    let Palette { query, visible, total, selected, accent, tint, xray, card_radius, pill_radius, button_radius } = p;
    view! {
        view {
            test_id: "command-palette",
            accessibility_label: "Command Palette",
            accessibility_role: "dialog",
            style: "width: 100%; flex-shrink: 0; flex-direction: column; padding: 8px; gap: 6px; background-color: {PANEL_BG}; border-radius: {card_radius}px; border-width: 2px; border-color: {accent};",

            view {
                style: "width: 100%; flex-shrink: 0; flex-direction: row; justify-content: space-between; align-items: center;",
                view {
                    style: "flex-direction: row; align-items: center; gap: 6px;",
                    text { style: "color: {accent}; font-size: 11px;", "CMD+K PALETTE" }
                    text { style: "color: {TEXT_MUTED}; font-size: 10px;", "{total} matches" }
                }
                pressable {
                    test_id: "palette-close",
                    accessibility_label: "Close command palette",
                    style: "width: 40px; height: 20px; flex-shrink: 0; justify-content: center; align-items: center; background-color: {CONTROL_BG}; border-radius: {pill_radius}px; border-width: 1px; border-color: {BORDER_DEFAULT};",
                    onpress: move |_| state.update(|st| st.close_palette()),
                    text { style: "color: {TEXT_SECONDARY}; font-size: 9px;", "Esc" }
                }
            }

            textinput {
                test_id: "palette-input",
                placeholder: "Jump to view, task, accent, layout, snapshot...",
                value: "{query}",
                multiline: false,
                accessibility_label: "Command palette filter",
                accessibility_role: "searchbox",
                style: "width: 100%; height: 28px; flex-shrink: 0; padding-horizontal: 8px; background-color: {CARD_ALT_BG}; color: {TEXT_PRIMARY}; font-size: 11px; border-radius: {button_radius}px; border-width: {card_border(xray.get()).0}px; border-color: {card_border(xray.get()).1};",
                onchange: move |e| { let q = e.value().to_owned(); state.update(|st| st.set_palette_query(q)) },
                onsubmit: move |_| state.update(|st| { st.execute_palette_selected(); }),
                onkeydown: move |e| {
                    let (k, flags) = e.key();
                    state.update(|st| { dispatch_keydown(st, k, flags & 0b11 != 0); });
                },
            }

            if visible.with(Vec::is_empty) {
                view {
                    test_id: "palette-empty",
                    style: "width: 100%; height: 26px; justify-content: center; align-items: center; background-color: {CARD_ALT_BG}; border-radius: {pill_radius}px;",
                    text { style: "color: {TEXT_MUTED}; font-size: 10px;", "No matching commands" }
                }
            } else {
                view {
                    style: "width: 100%; flex-shrink: 0; flex-direction: column; gap: 4px;",
                    for (idx, item) in visible.enumerate() {
                        pressable {
                            key: "{item.category}/{item.label}",
                            test_id: "palette-item-{idx}",
                            style: "width: 100%; height: 26px; flex-shrink: 0; flex-direction: row; justify-content: space-between; align-items: center; padding-horizontal: 8px; background-color: {if selected.get() == idx.get() { tint.get() } else { CARD_BG }}; border-radius: {pill_radius}px; border-width: {control_border(xray.get(), selected.get() == idx.get(), accent.get()).0}px; border-color: {control_border(xray.get(), selected.get() == idx.get(), accent.get()).1};",
                            onpress: move |_| state.update(|st| { st.execute_palette_at(idx.get_untracked()); }),
                            view {
                                style: "flex-direction: row; align-items: center; gap: 6px; flex: 1;",
                                view {
                                    style: "height: 16px; flex-shrink: 0; justify-content: center; align-items: center; padding-horizontal: 5px; background-color: {CONTROL_BG}; border-radius: 4px;",
                                    text { style: "color: {accent}; font-size: 9px;", "{item.category}" }
                                }
                                text { style: "color: {if selected.get() == idx.get() { TEXT_PRIMARY } else { TEXT_SECONDARY }}; font-size: 10px;", "{item.label}" }
                            }
                            if selected.get() == idx.get() {
                                text { style: "color: {accent}; font-size: 9px;", "Enter" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Standalone wasm entry for size measurement: default workspace with the palette open.
pub fn palette_app() -> View {
    let mut st = WorkspaceState::default();
    st.toggle_palette();
    command_palette(nve_reactive::signal(st))
}

nve_reactive::export_web!(palette_app);
