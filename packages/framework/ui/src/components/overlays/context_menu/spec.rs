//! Native `ContextMenuSpec` compilation and stable `MenuItem::id` <-> `u32` action-ID table for
//! [`super::ContextMenu`].

use std::collections::HashMap;

use nativeview_context_menu::{
    ContextMenuItem, ContextMenuSpec, MenuAction, MenuItemState, MenuSubmenu, MenuSubmenuOptions,
};

use crate::parts::{MenuItem, MenuItemKind};

/// Stable monotonic `u32` action-ID table mapping `MenuItem::id` <-> native `u32` action IDs.
#[doc(hidden)]
#[derive(Default)]
pub struct StableActionIds {
    next_id: u32,
    str_to_num: HashMap<String, u32>,
    num_to_entry: HashMap<u32, (String, bool)>,
}

impl StableActionIds {
    pub fn sync_and_build_spec(&mut self, list: &[MenuItem]) -> ContextMenuSpec {
        self.num_to_entry.clear();
        ContextMenuSpec::new(self.build_items(list))
    }

    fn alloc_num(&mut self, id: &str) -> u32 {
        if let Some(&existing) = self.str_to_num.get(id) {
            return existing;
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let fresh = self.next_id;
        self.str_to_num.insert(id.to_owned(), fresh);
        fresh
    }

    fn build_leaf_action(&mut self, it: &MenuItem) -> MenuAction {
        let num = self.alloc_num(&it.id);
        self.num_to_entry
            .insert(num, (it.id.clone(), !it.is_interactive()));
        let mut action = MenuAction::new(num, it.label.clone());
        if let Some(ref icon) = it.icon {
            action = action.icon(icon.clone());
        }
        match (&it.subtitle, &it.shortcut) {
            (Some(sub), Some(sc)) => action = action.subtitle(format!("{sub} · {sc}")),
            (Some(sub), None) => action = action.subtitle(sub.clone()),
            (None, Some(sc)) => action = action.subtitle(sc.clone()),
            (None, None) => {}
        }
        if it.disabled {
            action = action.disabled();
        }
        if it.destructive {
            action = action.destructive();
        }
        if it.keeps_menu_open {
            action = action.keeps_menu_presented();
        }
        match it.kind {
            MenuItemKind::Checkbox { checked } | MenuItemKind::Radio { checked } => {
                action = action.state(if checked {
                    MenuItemState::On
                } else {
                    MenuItemState::Off
                });
            }
            _ => {}
        }
        action
    }

    fn build_items(&mut self, list: &[MenuItem]) -> Vec<ContextMenuItem> {
        let mut out = Vec::with_capacity(list.len());
        let mut i = 0;
        while i < list.len() {
            let it = &list[i];
            match it.kind {
                MenuItemKind::Separator => {
                    out.push(ContextMenuItem::Separator);
                    i += 1;
                }
                MenuItemKind::Heading => {
                    let num = self.alloc_num(&it.id);
                    let title = it.label.clone();
                    i += 1;
                    let section_start = i;
                    while i < list.len()
                        && !matches!(
                            list[i].kind,
                            MenuItemKind::Heading | MenuItemKind::Separator
                        )
                    {
                        i += 1;
                    }
                    let section_kids = self.build_items(&list[section_start..i]);
                    let sub = MenuSubmenu::new(num, title, section_kids).display_inline();
                    out.push(ContextMenuItem::Submenu(sub));
                }
                MenuItemKind::Radio { .. } if it.group.is_some() => {
                    let grp = it.group.clone().unwrap_or_default();
                    let mut radio_items = Vec::new();
                    while i < list.len()
                        && matches!(list[i].kind, MenuItemKind::Radio { .. })
                        && list[i].group.as_deref() == Some(grp.as_str())
                    {
                        radio_items.push(ContextMenuItem::Action(self.build_leaf_action(&list[i])));
                        i += 1;
                    }
                    let grp_num = self.alloc_num(&format!("__radio_grp_{grp}"));
                    let sub = MenuSubmenu::new(grp_num, String::new(), radio_items)
                        .display_inline()
                        .single_selection();
                    out.push(ContextMenuItem::Submenu(sub));
                }
                _ if it.is_submenu() => {
                    let num = self.alloc_num(&it.id);
                    let kids = self.build_items(&it.children);
                    let mut sub = MenuSubmenu::new(num, it.label.clone(), kids);
                    if let Some(ref icon) = it.icon {
                        sub = sub.icon(icon.clone());
                    }
                    if let Some(ref s) = it.subtitle {
                        sub = sub.subtitle(s.clone());
                    }
                    if it.destructive {
                        sub.options |= MenuSubmenuOptions::DESTRUCTIVE;
                    }
                    out.push(ContextMenuItem::Submenu(sub));
                    i += 1;
                }
                _ => {
                    out.push(ContextMenuItem::Action(self.build_leaf_action(it)));
                    i += 1;
                }
            }
        }
        out
    }

    pub fn resolve_enabled(&self, native_item_id: u32) -> Option<String> {
        self.num_to_entry
            .get(&native_item_id)
            .filter(|(_, disabled)| !*disabled)
            .map(|(id, _)| id.clone())
    }
}
