//! Tests plumbing `WinNativeSemantics` (`disabled`, `busy`, `default_role`, `focusable`) into
//! `WinA11yBridge` and the C-ABI `nv_a11y_win_sync_scene` entry point as fallbacks when explicit
//! `nv.accessibility` / `nv.interaction` properties are absent.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};

use accesskit::{Action, Role};
use nativeview_accessibility_windows::ffi::{
    nv_a11y_win_activate, nv_a11y_win_create, nv_a11y_win_destroy, nv_a11y_win_sync_scene,
};
use nativeview_accessibility_windows::{
    NativeNodeSemantics, NativeSemanticsReader, NoopResources, WinA11yBridge,
};
mod common;

use common::PublishedScene;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, TextContent};

struct MapNativeSemantics(HashMap<u32, NativeNodeSemantics>);

impl NativeSemanticsReader for MapNativeSemantics {
    fn read(&self, node_id: u32) -> Option<NativeNodeSemantics> {
        self.0.get(&node_id).copied()
    }
}

unsafe extern "C" fn map_sem_lookup(
    ctx: *mut c_void,
    node_id: u32,
    out_disabled: *mut u8,
    out_busy: *mut u8,
    out_default_role: *mut i16,
    out_focusable: *mut i8,
) -> c_int {
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: test passes a live `&MapNativeSemantics`.
    let map = unsafe { &*ctx.cast::<MapNativeSemantics>() };
    let Some(sem) = map.0.get(&node_id) else {
        return 0;
    };
    if !out_disabled.is_null() {
        // SAFETY: caller provides writable out pointer.
        unsafe { *out_disabled = u8::from(sem.disabled) };
    }
    if !out_busy.is_null() {
        // SAFETY: caller provides writable out pointer.
        unsafe { *out_busy = u8::from(sem.busy) };
    }
    if !out_default_role.is_null() {
        // SAFETY: caller provides writable out pointer.
        unsafe {
            *out_default_role = sem.default_role.map_or(-1, i16::from);
        }
    }
    if !out_focusable.is_null() {
        // SAFETY: caller provides writable out pointer.
        unsafe {
            *out_focusable = match sem.focusable {
                None => -1,
                Some(false) => 0,
                Some(true) => 1,
            };
        }
    }
    1
}

#[test]
fn native_semantics_fallback_role_busy_disabled_and_explicit_override() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (pressable, overridden) = {
        let mut tx = store.tx();
        let pressable = tx.create();
        let overridden = tx.create();
        tx.set_children(NodeId::ROOT, &[pressable, overridden]);
        tx.edit::<TextContent>(pressable).text("Save");
        // Explicit AriaRole::Link on `overridden` must take precedence over fallback Button.
        tx.edit::<Accessibility>(overridden)
            .role(Some(AriaRole::Link))
            .label("Docs");
        tx.commit_into(&mut changes);
        (pressable, overridden)
    };

    let mut sem_map = MapNativeSemantics(HashMap::new());
    sem_map.0.insert(
        pressable.raw(),
        NativeNodeSemantics {
            disabled: true,
            busy: true,
            default_role: Some(AriaRole::Button as u8),
            focusable: Some(false),
        },
    );
    sem_map.0.insert(
        overridden.raw(),
        NativeNodeSemantics {
            disabled: false,
            busy: true,
            default_role: Some(AriaRole::Button as u8),
            focusable: Some(true),
        },
    );

    let mut mirror = WinA11yBridge::new();
    mirror.activate();
    let pub1 = PublishedScene::build(&store, &changes, 1, 1, vec![]);
    let view1 = pub1.view(&store);

    // SAFETY: `view1` borrows live local slices for this call.
    let upd1 = unsafe {
        mirror.sync_scene_with_native_semantics(
            &view1,
            &NoopResources,
            &sem_map,
            0,
            1.0,
            "NativeSemTest",
        )
    }
    .expect("initial tree update");

    let press_ak = mirror.encode_store_node_id(pressable);
    let over_ak = mirror.encode_store_node_id(overridden);
    let press_n1 = upd1.nodes.iter().find(|(id, _)| *id == press_ak).map(|(_, n)| n).unwrap();
    let over_n1 = upd1.nodes.iter().find(|(id, _)| *id == over_ak).map(|(_, n)| n).unwrap();

    assert_eq!(press_n1.role(), Role::Button, "fallback default_role must project Role::Button");
    assert!(press_n1.is_busy(), "fallback busy must mark AccessKit node busy");
    assert!(press_n1.is_disabled(), "fallback disabled must mark AccessKit node disabled");

    assert_eq!(over_n1.role(), Role::Link, "explicit nv.accessibility role must win over default_role");
    assert!(over_n1.is_busy(), "fallback busy still applies when explicit busy is false");
    assert!(!over_n1.is_disabled());
    assert!(over_n1.supports_action(Action::Focus), "fallback focusable=true enables Focus action");

    // Frame 2: loading finishes -> busy=false, disabled=false, focusable=true.
    sem_map.0.insert(
        pressable.raw(),
        NativeNodeSemantics {
            disabled: false,
            busy: false,
            default_role: Some(AriaRole::Button as u8),
            focusable: Some(true),
        },
    );
    let mut changes2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(pressable).text("Save now");
        tx.commit_into(&mut changes2);
    }
    let pub2 = PublishedScene::build(&store, &changes2, 2, 1, vec![]);
    let view2 = pub2.view(&store);
    // SAFETY: `view2` borrows live local slices for this call.
    let upd2 = unsafe {
        mirror.sync_scene_with_native_semantics(
            &view2,
            &NoopResources,
            &sem_map,
            0,
            1.0,
            "NativeSemTest",
        )
    }
    .expect("incremental update clearing busy/disabled");

    let press_n2 = upd2.nodes.iter().find(|(id, _)| *id == press_ak).map(|(_, n)| n).unwrap();
    assert_eq!(press_n2.role(), Role::Button);
    assert!(!press_n2.is_busy(), "clearing busy must clear AccessKit busy state");
    assert!(!press_n2.is_disabled(), "clearing disabled must clear AccessKit disabled state");
    assert!(press_n2.supports_action(Action::Focus));

    // Frame 3: detach native semantics -> fallback role reverts cleanly.
    sem_map.0.remove(&pressable.raw());
    let mut changes3 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(pressable).disabled(false);
        tx.commit_into(&mut changes3);
    }
    let pub3 = PublishedScene::build(&store, &changes3, 3, 1, vec![]);
    let view3 = pub3.view(&store);
    // SAFETY: `view3` borrows live local slices for this call.
    let upd3 = unsafe {
        mirror.sync_scene_with_native_semantics(
            &view3,
            &NoopResources,
            &sem_map,
            0,
            1.0,
            "NativeSemTest",
        )
    }
    .expect("incremental update reverting fallback role");
    let press_n3 = upd3.nodes.iter().find(|(id, _)| *id == press_ak).map(|(_, n)| n).unwrap();
    assert_ne!(press_n3.role(), Role::Button, "detached native semantics must not leave stale Button role");

    // C-ABI entry point accepts `NvA11yWinNativeSemanticsLookupFn` cleanly.
    let title = b"NativeSemCAbi\0";
    // SAFETY: portable test handle lifecycle.
    unsafe {
        let handle = nv_a11y_win_create(core::ptr::null_mut(), 1, None, core::ptr::null_mut());
        assert!(!handle.is_null());
        nv_a11y_win_activate(handle);
        let synced = nv_a11y_win_sync_scene(
            handle,
            &view1,
            None,
            core::ptr::null_mut(),
            Some(map_sem_lookup),
            (&raw const sem_map).cast_mut().cast::<c_void>(),
            0,
            1.0,
            title.as_ptr().cast::<c_char>(),
        );
        #[cfg(not(windows))]
        assert_eq!(synced, 1);
        #[cfg(windows)]
        let _ = synced;
        nv_a11y_win_destroy(handle);
    }
}
