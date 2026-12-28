//! `CountingAlloc` guard: steady-state `nativeview-context-menu` reads and zero-copy
//! `ContextMenuSpecView` / `ContextMenuDeferredView` traversal make zero heap allocations.

use std::hint::black_box;

use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition, ContextMenu,
    ContextMenuDeferred, ContextMenuElementRef, ContextMenuItem, ContextMenuSpec, ContextMenuValue,
    MenuAccessory, MenuAction, MenuElementSize, MenuIconRenderingMode, MenuItemState, MenuSubmenu,
    PreviewCommitStyle, PreviewConfig, PreviewSize, read_context_menu_deferred,
    read_context_menu_spec,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn context_menu_steady_state_reads_and_traversal_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let pv = tx.create();
        let target_child = tx.create();
        let acc1 = tx.create();
        let acc2 = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n, pv, target_child, acc1, acc2]);
        let accent = Rgba::rgb(0x25, 0x63, 0xEB).to_word();
        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(1, "Copy")
                .subtitle("Copy text")
                .icon("doc.on.doc")
                .icon_color(accent)
                .icon_rendering(MenuIconRenderingMode::Hierarchical)
                .state(MenuItemState::On)
                .into(),
            MenuSubmenu::new(
                2,
                "More",
                vec![
                    MenuAction::new(3, "Archive").into(),
                    ContextMenuItem::Separator,
                    MenuAction::new(4, "Delete").destructive().into(),
                ],
            )
            .icon("ellipsis.circle")
            .icon_color(accent)
            .icon_rendering(MenuIconRenderingMode::Multicolor)
            .preferred_element_size(MenuElementSize::Small)
            .display_inline()
            .into(),
            ContextMenuItem::Deferred { deferred_id: 9 },
        ])
        .title("Actions")
        .preferred_element_size(MenuElementSize::Medium)
        .preview(
            PreviewConfig::custom(pv)
                .target_node(target_child)
                .background_color(0xFF1E_293B)
                .commit_style(PreviewCommitStyle::Pop)
                .size_mode(PreviewSize::Stretch),
        )
        .accessory(
            MenuAccessory::new(acc1)
                .location(AccessoryLocation::Preview)
                .edge(AccessoryEdge::Auto)
                .alignment(AccessoryAlignment::StretchTarget)
                .offset(0.0, -12.0)
                .transition(AccessoryTransition::Slide)
                .transition_delay_ms(80),
        )
        .accessory(
            MenuAccessory::new(acc2)
                .location(AccessoryLocation::Menu)
                .edge(AccessoryEdge::Bottom)
                .alignment(AccessoryAlignment::StretchScreen)
                .interactive(false)
                .transition(AccessoryTransition::Fade)
                .transition_delay_ms(120),
        );

        ContextMenuValue {
            spec: Some(spec),
            deferred_resolution: Some(ContextMenuDeferred::single(
                1,
                9,
                vec![MenuAction::new(10, "Resolved").into()],
            )),
            disabled: false,
            label: "Card menu".to_owned(),
            dismiss_revision: 1,
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());
        n
    };

    let (acc, allocs) = count_allocs(|| {
        let mut total = 0usize;
        for _ in 0..64 {
            if let Some(row) = store.try_row::<ContextMenu>(black_box(node)) {
                total += row.label().len() + row.dismiss_revision() as usize;
                if let Some(spec) = read_context_menu_spec(&store, row.spec()) {
                    total += spec.title().len() + (spec.preferred_element_size() as usize);
                    if let Some(pv) = spec.preview() {
                        total += usize::from(pv.custom_node_id.is_some())
                            + usize::from(pv.target_node_id.is_some())
                            + pv.background_color.unwrap_or(0) as usize
                            + (pv.size_mode as usize);
                    }
                    let accessories = spec.accessories();
                    total += accessories.len();
                    for a in accessories.iter() {
                        total += a.node_id.raw() as usize
                            + usize::from(a.interactive)
                            + (a.location as usize)
                            + (a.edge as usize)
                            + (a.alignment as usize)
                            + (a.transition as usize)
                            + (a.transition_delay_ms.raw() as usize);
                    }
                    for elem in spec.items().iter() {
                        match elem {
                            ContextMenuElementRef::Action {
                                title,
                                subtitle,
                                icon,
                                icon_color,
                                icon_rendering,
                                ..
                            } => {
                                total += title.len()
                                    + subtitle.map_or(0, str::len)
                                    + icon.map_or(0, str::len)
                                    + icon_color.unwrap_or(0) as usize
                                    + (icon_rendering as usize);
                            }
                            ContextMenuElementRef::Submenu {
                                title,
                                icon_color,
                                icon_rendering,
                                preferred_element_size,
                                children,
                                ..
                            } => {
                                total += title.len()
                                    + children.len()
                                    + icon_color.unwrap_or(0) as usize
                                    + (icon_rendering as usize)
                                    + (preferred_element_size as usize);
                                for c in children.iter() {
                                    if let ContextMenuElementRef::Action { title, .. } = c {
                                        total += title.len();
                                    }
                                }
                            }
                            ContextMenuElementRef::Separator => total += 1,
                            ContextMenuElementRef::Deferred { deferred_id } => {
                                total += deferred_id as usize;
                            }
                        }
                    }
                }
                if let Some(def) = read_context_menu_deferred(&store, row.deferred_resolution())
                    && let Some(items) = def.find(9)
                {
                    total += items.len();
                }
            }
        }
        total
    });

    assert!(acc > 0);
    assert_eq!(
        allocs, 0,
        "`ContextMenu` reads and zero-copy spec/deferred traversal must make 0 heap allocations"
    );
}
