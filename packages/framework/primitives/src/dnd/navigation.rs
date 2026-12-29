//! Keyboard drag navigation (enabled-sibling insertion-slot model, current-lane axis/RTL, 2D grid
//! row stepping), collision/scroll cache maintenance, target revalidation, and disjoint-borrow
//! ARIA live-region announcements for [`super::engine::DragDropEngine`].

use nativeview_abi::Key64;

use super::collision::{CollisionHit, CollisionTarget};
use super::engine::{ContainerEntry, DragDropEngine, ItemEntry};
use super::geometry::{DndAxis, DndContainerId, DndItemId, DndPoint, DndRect, DropPosition};
use super::keyboard::{
    DefaultDndAnnouncements, DndAnnouncementKind, DndAnnouncements, DndKeyCommand, parse_dnd_key,
};
use super::types::{DndEvent, DragInputMode};

#[inline]
fn find_item_label(items: &[ItemEntry], id: DndItemId) -> &str {
    items
        .iter()
        .find(|it| it.desc.id == id)
        .map_or("", |it| it.desc.label.as_str())
}

#[inline]
fn find_container_label(containers: &[ContainerEntry], id: DndContainerId) -> &str {
    containers
        .iter()
        .find(|c| c.desc.id == id)
        .map_or("", |c| c.desc.label.as_str())
}

#[inline]
fn format_announcement(
    custom: Option<&dyn DndAnnouncements>,
    kind: DndAnnouncementKind<'_>,
    out: &mut String,
) {
    out.clear();
    match custom {
        Some(fmt) => fmt.format(kind, out),
        None => DefaultDndAnnouncements.format(kind, out),
    }
}

impl DragDropEngine {
    /// Handles keyboard DnD commands on `item` (`Space`/`Enter` lift & drop, Arrow keys move
    /// within and across containers using the active container's axis/RTL, `Escape` cancel).
    pub fn handle_key(&mut self, item: DndItemId, key: &str, now_ms: u64) -> Option<DndEvent> {
        self.last_event_ms = now_ms;
        let is_kbd_active = self
            .active
            .is_some_and(|a| a.mode == DragInputMode::Keyboard && a.item == item);

        // Escape cancels cleanly even if the active keyboard container was removed mid-drag.
        if is_kbd_active && key == "Escape" {
            return self.cancel(now_ms);
        }

        let (axis, rtl) = if is_kbd_active {
            let cur_container = self.active?.kbd_container;
            self.container_axis_rtl(cur_container)
                .or_else(|| self.item_container_axis_rtl(item))
                .unwrap_or((DndAxis::Vertical, false))
        } else {
            self.item_container_axis_rtl(item)?
        };

        match parse_dnd_key(key, axis, rtl, is_kbd_active) {
            DndKeyCommand::None => None,
            DndKeyCommand::LiftOrDrop => {
                if is_kbd_active {
                    self.commit_drop(now_ms)
                } else if self.active.is_none() {
                    let rect = {
                        let entry = self.items.iter().find(|it| it.desc.id == item)?;
                        if entry.desc.disabled {
                            return None;
                        }
                        entry.desc.rect
                    };
                    // Clear any pending pointer/touch activation so a stale timer cannot hijack
                    // the newly started keyboard drag.
                    self.clear_pending_pointer();
                    let center = rect.center();
                    let grab = DndPoint::new(rect.width * 0.5, rect.height * 0.5);
                    self.activate_drag(item, DragInputMode::Keyboard, center, grab, now_ms)
                } else {
                    None
                }
            }
            DndKeyCommand::Cancel if is_kbd_active => self.cancel(now_ms),
            DndKeyCommand::MovePrev if is_kbd_active => self.step_keyboard_slot(-1),
            DndKeyCommand::MoveNext if is_kbd_active => self.step_keyboard_slot(1),
            DndKeyCommand::MoveCrossPrev if is_kbd_active => {
                if axis == DndAxis::Grid {
                    let stride = self.estimate_grid_columns(self.active?.kbd_container);
                    self.step_keyboard_slot(-(stride as isize))
                        .or_else(|| self.step_keyboard_container(-1))
                } else {
                    self.step_keyboard_container(-1)
                }
            }
            DndKeyCommand::MoveCrossNext if is_kbd_active => {
                if axis == DndAxis::Grid {
                    let stride = self.estimate_grid_columns(self.active?.kbd_container);
                    self.step_keyboard_slot(stride as isize)
                        .or_else(|| self.step_keyboard_container(1))
                } else {
                    self.step_keyboard_container(1)
                }
            }
            _ => None,
        }
    }

    /// Counts enabled items in `container` (excluding `exclude`) positioned strictly before
    /// `before_index` so `kbd_slot` lives in the exact same enabled-sibling coordinate system as
    /// `step_keyboard_slot`.
    pub(super) fn enabled_rank_before(
        &self,
        container: DndContainerId,
        exclude: DndItemId,
        before_index: usize,
    ) -> usize {
        self.items
            .iter()
            .filter(|entry| {
                entry.desc.container == container
                    && !entry.desc.disabled
                    && entry.desc.id != exclude
                    && entry.desc.index < before_index
            })
            .count()
    }

    fn step_keyboard_slot(&mut self, delta: isize) -> Option<DndEvent> {
        let active = self.active?;
        let container = active.kbd_container;

        let sibling_count = self
            .items
            .iter()
            .filter(|entry| {
                entry.desc.container == container
                    && !entry.desc.disabled
                    && entry.desc.id != active.item
            })
            .count();
        if sibling_count == 0 {
            return None;
        }
        let max_slot = sibling_count;
        let clamped_cur = active.kbd_slot.min(max_slot);
        let next_slot_signed = clamped_cur as isize + delta;
        if next_slot_signed < 0 || (next_slot_signed as usize) > max_slot {
            return None;
        }
        let next_slot = next_slot_signed as usize;
        if next_slot == clamped_cur {
            return None;
        }

        let (target_rank, position) = if next_slot < sibling_count {
            (next_slot, DropPosition::Before)
        } else {
            (sibling_count - 1, DropPosition::After)
        };
        let target_entry = self.nth_enabled_sibling(container, active.item, target_rank)?;
        let hit = CollisionHit {
            container,
            item: Some(target_entry.desc.id),
            index: target_entry.desc.index,
            position,
            rect: target_entry.desc.rect,
            score: 0.0,
        };
        if let Some(a) = self.active.as_mut() {
            a.kbd_slot = next_slot;
            a.pointer = hit.rect.center();
            a.target = Some(hit);
        }
        self.announce_move(active.item, hit);
        Some(DndEvent::DragOver {
            item: active.item,
            hit: Some(hit),
        })
    }

    fn step_keyboard_container(&mut self, dir: isize) -> Option<DndEvent> {
        let active = self.active?;
        let eligible_len = self.containers.len();
        if eligible_len <= 1 {
            return None;
        }
        let cur_pos = self
            .containers
            .iter()
            .position(|c| c.desc.id == active.kbd_container)?;
        let mut next_pos = cur_pos as isize + dir;
        let mut dest_container: Option<&ContainerEntry> = None;
        while next_pos >= 0 && (next_pos as usize) < eligible_len {
            let cand = &self.containers[next_pos as usize];
            if !cand.desc.disabled && (cand.desc.accept_groups & active.group) != 0 {
                dest_container = Some(cand);
                break;
            }
            next_pos += dir;
        }
        let dest = dest_container?;
        let dest_id = dest.desc.id;
        let dest_rect = dest.desc.rect;

        let first_item = self.nth_enabled_sibling(dest_id, active.item, 0);
        let (hit, new_slot) = match first_item {
            Some(it) => (
                CollisionHit {
                    container: dest_id,
                    item: Some(it.desc.id),
                    index: it.desc.index,
                    position: DropPosition::Before,
                    rect: it.desc.rect,
                    score: 0.0,
                },
                0,
            ),
            None => (
                CollisionHit {
                    container: dest_id,
                    item: None,
                    index: 0,
                    position: DropPosition::On,
                    rect: dest_rect,
                    score: 0.0,
                },
                0,
            ),
        };
        if let Some(a) = self.active.as_mut() {
            a.kbd_container = dest_id;
            a.kbd_slot = new_slot;
            a.pointer = hit.rect.center();
            a.target = Some(hit);
        }
        self.announce_move(active.item, hit);
        Some(DndEvent::DragOver {
            item: active.item,
            hit: Some(hit),
        })
    }

    fn nth_enabled_sibling(
        &self,
        container: DndContainerId,
        exclude: DndItemId,
        rank: usize,
    ) -> Option<&ItemEntry> {
        let mut prev_min: Option<(usize, u32)> = None;
        let mut chosen: Option<&ItemEntry> = None;
        for _ in 0..=rank {
            let mut next_best: Option<&ItemEntry> = None;
            for entry in &self.items {
                if entry.desc.container != container
                    || entry.desc.disabled
                    || entry.desc.id == exclude
                {
                    continue;
                }
                let key = (entry.desc.index, entry.order);
                if prev_min.is_some_and(|p| key <= p) {
                    continue;
                }
                if next_best.is_none_or(|b| key < (b.desc.index, b.order)) {
                    next_best = Some(entry);
                }
            }
            let picked = next_best?;
            prev_min = Some((picked.desc.index, picked.order));
            chosen = Some(picked);
        }
        chosen
    }

    fn estimate_grid_columns(&self, container: DndContainerId) -> usize {
        let mut first_y: Option<f32> = None;
        let mut cols = 0usize;
        for entry in &self.items {
            if entry.desc.container != container || !entry.desc.rect.is_valid() {
                continue;
            }
            let y = entry.desc.rect.y;
            match first_y {
                None => {
                    first_y = Some(y);
                    cols = 1;
                }
                Some(fy) if (y - fy).abs() <= entry.desc.rect.height * 0.5 => {
                    cols += 1;
                }
                _ => {}
            }
        }
        cols.max(1)
    }

    pub(super) fn rebuild_caches(&mut self) {
        self.collision_cache.clear();
        self.scroll_cache.clear();
        self.scroll_remainders.clear();
        self.scroll_container_indices.clear();
        let active_item = self.active.map(|a| a.item);
        let active_group = self.active.map_or(u64::MAX, |a| a.group);

        for (c_idx, c) in self.containers.iter().enumerate() {
            if let Some(scroll) = c.desc.scroll {
                self.scroll_cache.push(scroll);
                self.scroll_remainders.push(c.scroll_rem);
                self.scroll_container_indices.push(c_idx);
            }
            if c.desc.disabled || (c.desc.accept_groups & active_group) == 0 {
                continue;
            }
            if c.desc.rect.is_valid() {
                self.collision_cache.push(CollisionTarget {
                    container: c.desc.id,
                    item: None,
                    index: 0,
                    rect: c.desc.rect,
                    axis: c.desc.axis,
                    rtl: c.desc.rtl,
                    zone: c.desc.zone,
                    order: c.order,
                });
            }
        }

        for it in &self.items {
            if it.desc.disabled || Some(it.desc.id) == active_item || !it.desc.rect.is_valid() {
                continue;
            }
            let Some(c) = self
                .containers
                .iter()
                .find(|c| c.desc.id == it.desc.container)
            else {
                continue;
            };
            if c.desc.disabled || (c.desc.accept_groups & active_group) == 0 {
                continue;
            }
            self.collision_cache.push(CollisionTarget {
                container: it.desc.container,
                item: Some(it.desc.id),
                index: it.desc.index,
                rect: it.desc.rect,
                axis: c.desc.axis,
                rtl: c.desc.rtl,
                zone: it.desc.zone,
                order: it.order,
            });
        }
    }

    /// Revalidates `active.target` (refreshing live `index`/`rect` or clearing if ineligible) and
    /// `hover_expand` (clearing if group acceptance, collapsibility, disabled, or containment
    /// changed).
    pub(super) fn validate_active_target_and_hover(&mut self) {
        if let Some(active) = self.active
            && let Some(mut hit) = active.target
        {
            if let Some(cand) = self
                .collision_cache
                .iter()
                .find(|c| c.container == hit.container && c.item == hit.item)
            {
                hit.index = cand.index;
                hit.rect = cand.rect;
                if let Some(a) = self.active.as_mut() {
                    a.target = Some(hit);
                }
            } else if let Some(a) = self.active.as_mut() {
                a.target = None;
            }
        }
        if let Some(hover_key) = self.hover_expand.current_target() {
            let active_group = self.active.map_or(0, |a| a.group);
            let ptr = self.active.map(|a| a.pointer);
            let still_valid = ptr.is_some_and(|p| {
                self.items.iter().any(|it| {
                    it.desc.id.0 == hover_key
                        && it.desc.collapsible
                        && !it.desc.disabled
                        && it.desc.rect.contains(p)
                        && self.containers.iter().any(|c| {
                            c.desc.id == it.desc.container
                                && !c.desc.disabled
                                && (c.desc.accept_groups & active_group) != 0
                        })
                }) || self.containers.iter().any(|c| {
                    c.desc.id.0 == hover_key
                        && c.desc.collapsible
                        && !c.desc.disabled
                        && (c.desc.accept_groups & active_group) != 0
                        && c.desc.rect.contains(p)
                })
            });
            if !still_valid {
                self.hover_expand.reset();
            }
        }
    }

    pub(super) fn sync_container_rect_in_caches(&mut self, id: DndContainerId, rect: DndRect) {
        for cand in &mut self.collision_cache {
            if cand.container == id && cand.item.is_none() {
                cand.rect = rect;
            }
        }
        for scroll in &mut self.scroll_cache {
            if scroll.container_id == id {
                scroll.viewport_rect = rect;
            }
        }
    }

    /// Resolves a collapsible hover-expand key ONLY when `pointer` is physically inside the
    /// target's measured rectangle AND the owning container accepts the dragged item's group.
    pub(super) fn collapsible_key_for_contained_hit(
        &self,
        pointer: DndPoint,
        hit: CollisionHit,
    ) -> Option<Key64> {
        let active_group = self.active.map_or(u64::MAX, |a| a.group);
        if let Some(item_id) = hit.item
            && self.items.iter().any(|it| {
                it.desc.id == item_id
                    && it.desc.collapsible
                    && !it.desc.disabled
                    && it.desc.rect.contains(pointer)
                    && self.containers.iter().any(|c| {
                        c.desc.id == it.desc.container
                            && !c.desc.disabled
                            && (c.desc.accept_groups & active_group) != 0
                    })
            })
        {
            return Some(item_id.0);
        }
        if self.containers.iter().any(|c| {
            c.desc.id == hit.container
                && c.desc.collapsible
                && !c.desc.disabled
                && (c.desc.accept_groups & active_group) != 0
                && c.desc.rect.contains(pointer)
        }) {
            return Some(hit.container.0);
        }
        None
    }

    fn container_axis_rtl(&self, container: DndContainerId) -> Option<(DndAxis, bool)> {
        self.containers
            .iter()
            .find(|c| c.desc.id == container)
            .map(|c| (c.desc.axis, c.desc.rtl))
    }

    fn item_container_axis_rtl(&self, item: DndItemId) -> Option<(DndAxis, bool)> {
        let entry = self.items.iter().find(|it| it.desc.id == item)?;
        self.container_axis_rtl(entry.desc.container)
    }

    pub(super) fn container_item_count(&self, id: DndContainerId) -> usize {
        self.items
            .iter()
            .filter(|it| it.desc.container == id)
            .count()
    }

    fn announce_container_slot(
        &mut self,
        item: DndItemId,
        container: DndContainerId,
        index: usize,
        dropped: bool,
    ) {
        let total = self.container_item_count(container);
        let item_l = find_item_label(&self.items, item);
        let cont_l = find_container_label(&self.containers, container);
        let kind = if dropped {
            DndAnnouncementKind::Dropped {
                item: item_l,
                container: cont_l,
                index,
                total,
            }
        } else {
            DndAnnouncementKind::PickedUp {
                item: item_l,
                container: cont_l,
                index,
                total,
            }
        };
        format_announcement(
            self.custom_announcements.as_deref(),
            kind,
            &mut self.announcement,
        );
        self.announcement_seq = self.announcement_seq.wrapping_add(1);
    }

    pub(super) fn announce_pickup(
        &mut self,
        item: DndItemId,
        container: DndContainerId,
        index: usize,
    ) {
        self.announce_container_slot(item, container, index, false);
    }

    pub(super) fn announce_move(&mut self, item: DndItemId, hit: CollisionHit) {
        let total = self.container_item_count(hit.container);
        let item_l = find_item_label(&self.items, item);
        let cont_l = find_container_label(&self.containers, hit.container);
        let kind = match hit.item {
            Some(target_id) => DndAnnouncementKind::Moved {
                item: item_l,
                target: find_item_label(&self.items, target_id),
                position: hit.position,
                container: cont_l,
                index: hit.index,
                total,
            },
            None => DndAnnouncementKind::MovedToEmpty {
                item: item_l,
                container: cont_l,
            },
        };
        format_announcement(
            self.custom_announcements.as_deref(),
            kind,
            &mut self.announcement,
        );
        self.announcement_seq = self.announcement_seq.wrapping_add(1);
    }

    pub(super) fn announce_drop(
        &mut self,
        item: DndItemId,
        container: DndContainerId,
        index: usize,
    ) {
        self.announce_container_slot(item, container, index, true);
    }

    pub(super) fn announce_cancel(
        &mut self,
        item: DndItemId,
        container: DndContainerId,
        index: usize,
    ) {
        let kind = DndAnnouncementKind::Cancelled {
            item: find_item_label(&self.items, item),
            container: find_container_label(&self.containers, container),
            index,
        };
        format_announcement(
            self.custom_announcements.as_deref(),
            kind,
            &mut self.announcement,
        );
        self.announcement_seq = self.announcement_seq.wrapping_add(1);
    }
}
