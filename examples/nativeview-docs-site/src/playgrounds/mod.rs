//! Registry of all 7 interactive `nativeview-view` playgrounds embedded in `docs/content/`.

pub mod box_shapes;
pub mod camera_stage;
pub mod canvas_draw1;
pub mod crdt_simulator;
pub mod devtools_sandbox;
pub mod modules;
pub mod motion_stage;
pub mod native_controls;
pub mod router_sandbox;
pub mod ui;
pub mod virtual_list;

use std::sync::{Arc, OnceLock};

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};

use box_shapes::{BOX_SHAPES_SOURCE, BoxShapesDemo};
use canvas_draw1::{CANVAS_DRAW1_SOURCE, CanvasDraw1Demo};
use crdt_simulator::{CRDT_SIMULATOR_SOURCE, CrdtSimulatorDemo};
use devtools_sandbox::{DEVTOOLS_SANDBOX_SOURCE, DevToolsSandboxDemo};
use native_controls::{NATIVE_CONTROLS_SOURCE, NativeControlsDemo};
use router_sandbox::{ROUTER_SANDBOX_SOURCE, RouterSandboxDemo};
use ui::{UI_PLAYGROUND_SOURCE, UiPlaygroundDemo};
use virtual_list::{VIRTUAL_LIST_SOURCE, VirtualList100kDemo};

/// Build a fresh [`PlaygroundRegistry`] containing all 7 interactive docs demos.
pub fn build_playground_registry() -> PlaygroundRegistry {
    let mut reg = PlaygroundRegistry::new();

    reg.register(
        PlaygroundMeta::new(
            "ui-playground",
            "nativeview-ui Interactive Component Kitchen Sink",
            UI_PLAYGROUND_SOURCE,
        )
        .with_description(
            "Live Button variants, Switch, Checkbox, Input, Badge, Tabs, and Toast notifications.",
        )
        .with_default_height(280),
        UiPlaygroundDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "native-controls",
            "Native OS Controls (All 11 Primitives)",
            NATIVE_CONTROLS_SOURCE,
        )
        .with_description(
            "Live NativeButton, NativeSwitch, NativeCheckbox, NativeSlider, NativeProgress, NativeStepper, NativeSelect, NativeSegmentedControl, NativeDatePicker, NativeTimePicker, and NativeColorPicker.",
        )
        .with_default_height(560),
        NativeControlsDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "virtual-list-100k",
            "100,000-Row VirtualList Benchmark Sandbox",
            VIRTUAL_LIST_SOURCE,
        )
        .with_description(
            "O(1) windowed virtualization across 100,000 rows with instant filters and jump controls.",
        )
        .with_default_height(300),
        VirtualList100kDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "router-sandbox",
            "nativeview-router Stack, Tabs, Modal & Guard Sandbox",
            ROUTER_SANDBOX_SOURCE,
        )
        .with_description(
            "Push/pop routes, toggle auth redirect guards, switch tabs, and inspect live history state.",
        )
        .with_default_height(260),
        RouterSandboxDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "canvas-draw1",
            "NV_DRAW1 Binary Vector Canvas",
            CANVAS_DRAW1_SOURCE,
        )
        .with_description(
            "Switch scenes, palettes, and stroke widths compiled directly to binary NV_DRAW1 draw ops.",
        )
        .with_default_height(260),
        CanvasDraw1Demo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "crdt-simulator",
            "Two-Peer Local-First Binary CRDT Simulator",
            CRDT_SIMULATOR_SOURCE,
        )
        .with_description(
            "Simulate offline partitions and binary NvCrdtDelta sync across LwwRegister, PnCounter, and OrSet.",
        )
        .with_default_height(290),
        CrdtSimulatorDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("box-shapes", "Shapes, Cutouts & Clipping", BOX_SHAPES_SOURCE)
            .with_description(
                "Switch one card between corner cutouts, corner styles, edge notches, callouts, and rounded polygons; toggle border, shadow, and child clipping.",
            )
            .with_default_height(380),
        BoxShapesDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "devtools-sandbox",
            "Live NativeView DevTools & Runtime Plugin Sandbox",
            DEVTOOLS_SANDBOX_SOURCE,
        )
        .with_description(
            "Inspect a live isolated app over NV_DEVTOOLS: edit styles, inspect Reactivity & A11y, and drive live Theme & Env, Router, Console, and custom Cart plugins.",
        )
        .with_default_height(600),
        DevToolsSandboxDemo::new,
    );

    crate::bento::register_bento_playgrounds(&mut reg);
    modules::register_all(&mut reg);

    reg
}

/// Returns the shared cached `Arc<PlaygroundRegistry>` for all 7 official playgrounds.
pub fn nv_docs_playground_registry() -> Arc<PlaygroundRegistry> {
    static REGISTRY: OnceLock<Arc<PlaygroundRegistry>> = OnceLock::new();
    Arc::clone(REGISTRY.get_or_init(|| Arc::new(build_playground_registry())))
}
