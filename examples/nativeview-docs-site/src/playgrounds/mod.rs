//! Registry of interactive `nativeview-view` playgrounds embedded in `docs/content/`.

pub mod box_shapes;
pub mod camera_stage;
pub mod canvas_draw1;
pub mod context_menu;
pub mod crdt_simulator;
#[cfg(feature = "devtools")]
pub mod devtools_sandbox;
pub mod headless_forms;
pub mod modules;
pub mod motion_stage;
pub mod native_controls;
pub mod router_sandbox;
pub mod theme_studio;
pub mod ui;
pub mod virtual_list;

use std::sync::{Arc, OnceLock};

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};

use box_shapes::{BOX_SHAPES_SOURCE, BoxShapesDemo};
use canvas_draw1::{CANVAS_DRAW1_SOURCE, CanvasDraw1Demo};
use crdt_simulator::{CRDT_SIMULATOR_SOURCE, CrdtSimulatorDemo};
#[cfg(feature = "devtools")]
use devtools_sandbox::{DEVTOOLS_SANDBOX_SOURCE, DevToolsSandboxDemo};
use headless_forms::{HEADLESS_FORMS_SOURCE, HeadlessFormsDemo};
use native_controls::{NATIVE_CONTROLS_SOURCE, NativeControlsDemo};
use router_sandbox::{ROUTER_SANDBOX_SOURCE, RouterSandboxDemo};
use theme_studio::{THEME_STUDIO_SOURCE, ThemeStudioDemo};
use ui::{UI_COMPONENTS_SOURCE, UiComponentsDemo};
use virtual_list::{VIRTUAL_LIST_SOURCE, VirtualList100kDemo};

/// Build a fresh [`PlaygroundRegistry`] containing all interactive docs demos.
pub fn build_playground_registry() -> PlaygroundRegistry {
    let mut reg = PlaygroundRegistry::new();

    reg.register(
        PlaygroundMeta::new("ui-components", "Project settings", UI_COMPONENTS_SOURCE)
            .with_description(
                "A settings card with an input, switch, save toast, and delete confirmation dialog.",
            )
            .with_default_height(320),
        UiComponentsDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "native-controls",
            "Native OS controls",
            NATIVE_CONTROLS_SOURCE,
        )
        .with_description(
            "Buttons, switches, checkboxes, sliders, progress bars, steppers, selects, segmented controls, and date, time, and color pickers.",
        )
        .with_default_height(560),
        NativeControlsDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "virtual-list-100k",
            "Virtual list",
            VIRTUAL_LIST_SOURCE,
        )
        .with_description(
            "Windowed scrolling over large datasets with live filters and row jump controls.",
        )
        .with_default_height(300),
        VirtualList100kDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "router-sandbox",
            "Router sandbox",
            ROUTER_SANDBOX_SOURCE,
        )
        .with_description(
            "Push and pop routes, toggle auth redirect guards, switch tabs, and inspect history state.",
        )
        .with_default_height(260),
        RouterSandboxDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "canvas-draw1",
            "Vector canvas",
            CANVAS_DRAW1_SOURCE,
        )
        .with_description(
            "Switch scenes, palettes, and stroke widths on a vector drawing surface.",
        )
        .with_default_height(260),
        CanvasDraw1Demo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "crdt-simulator",
            "Offline sync",
            CRDT_SIMULATOR_SOURCE,
        )
        .with_description(
            "Edit two peers while offline and merge concurrent changes across registers, counters, and sets.",
        )
        .with_default_height(290),
        CrdtSimulatorDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("box-shapes", "Shapes, cutouts, and clipping", BOX_SHAPES_SOURCE)
            .with_description(
                "Switch a card between corner cutouts, corner styles, edge notches, callouts, and rounded polygons with border and clipping toggles.",
            )
            .with_default_height(380),
        BoxShapesDemo::new,
    );

    #[cfg(feature = "devtools")]
    reg.register(
        PlaygroundMeta::new(
            "devtools-sandbox",
            "DevTools",
            DEVTOOLS_SANDBOX_SOURCE,
        )
        .with_description(
            "Inspect a live app, edit styles, review accessibility audits, and test runtime plugins.",
        )
        .with_default_height(600),
        DevToolsSandboxDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "theme-studio",
            "Theme studio",
            THEME_STUDIO_SOURCE,
        )
        .with_description(
            "Adjust skin, polarity, corner radius, accent color, density, and presentation policy with contrast readouts and Rust or TOML export.",
        )
        .with_default_height(640),
        ThemeStudioDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "headless-forms",
            "Headless form primitives",
            HEADLESS_FORMS_SOURCE,
        )
        .with_description(
            "Unstyled field, number input, PIN, tag, combobox, dropzone, and selection primitives with keyboard navigation and ARIA relations.",
        )
        .with_default_height(560),
        HeadlessFormsDemo::new,
    );

    crate::bento::register_bento_playgrounds(&mut reg);
    modules::register_all(&mut reg);

    reg
}

/// Returns the shared cached `Arc<PlaygroundRegistry>` for all official playgrounds.
pub fn nv_docs_playground_registry() -> Arc<PlaygroundRegistry> {
    static REGISTRY: OnceLock<Arc<PlaygroundRegistry>> = OnceLock::new();
    Arc::clone(REGISTRY.get_or_init(|| Arc::new(build_playground_registry())))
}
