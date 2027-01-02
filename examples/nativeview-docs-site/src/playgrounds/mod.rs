//! Registry of interactive `nativeview-view` playgrounds embedded in `docs/content/`,
//! partitioned into lazy code-split chunks (`pg_theme_studio`, `pg_camera_stage`,
//! `pg_motion_stage`, `pg_visuals`, `pg_controls`, `pg_systems`, `pg_devtools`, `pg_bento`) with
//! per-chunk lazy `*-web` system registration inside `setup: |cx|`.

pub mod box_shapes;
pub mod camera_stage;
pub mod canvas_draw1;
pub mod collection;
pub mod context_menu;
pub mod crdt_simulator;
#[cfg(feature = "devtools")]
pub mod devtools_sandbox;
pub mod dock_layout;
pub mod docked_sheet;
pub mod fading_scroll_edges;
pub mod headless_forms;
pub mod media_header;
pub mod modules;
pub mod motion_stage;
pub mod native_controls;
pub mod rounded_borders;
pub mod rounded_drawer;
pub mod router_sandbox;
pub mod sidebar_glide;
pub(crate) mod source;
pub mod theme_studio;
pub mod underlines;
pub mod ui;
pub mod virtual_list;

use std::sync::{Arc, OnceLock};

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

use box_shapes::{BOX_SHAPES_SOURCE, BoxShapesDemo};
use canvas_draw1::CANVAS_DRAW1_SOURCE;
use collection::{CollectionDemo, collection_source};
use crdt_simulator::{CRDT_SIMULATOR_SOURCE, CrdtSimulatorDemo};
#[cfg(feature = "devtools")]
use devtools_sandbox::{DEVTOOLS_SANDBOX_SOURCE, DevToolsSandboxDemo};
use dock_layout::{DockLayoutDemo, dock_layout_source};
use docked_sheet::{DockedSheetDemo, docked_sheet_source};
use fading_scroll_edges::{FadingScrollEdgesDemo, fading_scroll_edges_source};
use headless_forms::{HEADLESS_FORMS_SOURCE, HeadlessFormsDemo};
use media_header::{MediaHeaderDemo, media_header_source};
use native_controls::NATIVE_CONTROLS_SOURCE;
use rounded_borders::{RoundedBordersDemo, rounded_borders_source};
use rounded_drawer::{RoundedDrawerDemo, rounded_drawer_source};
use router_sandbox::{ROUTER_SANDBOX_SOURCE, RouterSandboxDemo};
use sidebar_glide::{SIDEBAR_GLIDE_SOURCE, SidebarGlideDemo};
use theme_studio::{THEME_STUDIO_SOURCE, ThemeStudioDemo};
use underlines::{UnderlinesDemo, underlines_source};
use ui::{UI_COMPONENTS_SOURCE, UiComponentsDemo};
use virtual_list::{VIRTUAL_LIST_SOURCE, VirtualList100kDemo};

/// Gives the page's direct host a service that only a lazy chunk needs, once per mounted surface.
/// `on` remembers the surface.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub(crate) fn provide_host_service(
    on: &std::sync::atomic::AtomicU32,
    provide: impl FnOnce(&nativeview_backend_web_runtime::WebDirectState),
) {
    if let Some(env) = nativeview_app::use_direct_host().peek_env()
        && let Some(state) = nativeview_backend_web_runtime::WebDirectState::from_env(env)
    {
        let surface = state.surface().reload_gen;
        if on.swap(surface, std::sync::atomic::Ordering::AcqRel) != surface {
            provide(&state);
        }
    }
}

define_split_view!(
    pg_theme_studio_split,
    "pg_theme_studio",
    || ThemeStudioDemo::new(),
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_theme_studio", |reg| {
            nativeview_color_picker_web::register(reg);
            nativeview_slider_web::register(reg);
            nativeview_checkbox_web::register(reg);
        });
        let _ = cx;
    }
);

pub(crate) const PG_SYS_UI_COMPONENTS: u8 = 0;
pub(crate) const PG_SYS_VIRTUAL_LIST: u8 = 1;
pub(crate) const PG_SYS_ROUTER: u8 = 2;
pub(crate) const PG_SYS_CRDT: u8 = 3;
pub(crate) const PG_SYS_BOX_SHAPES: u8 = 4;
pub(crate) const PG_SYS_HEADLESS_FORMS: u8 = 5;
pub(crate) const PG_SYS_MODULE_AI: u8 = 6;
pub(crate) const PG_SYS_DOCKED_SHEET: u8 = 7;
pub(crate) const PG_SYS_SIDEBAR_GLIDE: u8 = 8;
pub(crate) const PG_SYS_ROUNDED_DRAWER: u8 = 9;
pub(crate) const PG_SYS_FADING_SCROLL_EDGES: u8 = 10;
pub(crate) const PG_SYS_COLLECTION: u8 = 11;
pub(crate) const PG_SYS_MEDIA_HEADER: u8 = 12;
pub(crate) const PG_SYS_ROUNDED_BORDERS: u8 = 13;
pub(crate) const PG_SYS_DOCK_LAYOUT: u8 = 14;
pub(crate) const PG_SYS_UNDERLINES: u8 = 15;

#[cfg(feature = "devtools")]
define_split_view!(pg_devtools_split, "pg_devtools", || {
    DevToolsSandboxDemo::new()
});

define_split_view!(
    pub(crate) pg_systems_split,
    "pg_systems",
    |kind: u8| match kind {
        PG_SYS_UI_COMPONENTS => AnyView::new(UiComponentsDemo::new()),
        PG_SYS_VIRTUAL_LIST => AnyView::new(VirtualList100kDemo::new()),
        PG_SYS_ROUTER => AnyView::new(RouterSandboxDemo::new()),
        PG_SYS_CRDT => AnyView::new(CrdtSimulatorDemo::new()),
        PG_SYS_BOX_SHAPES => AnyView::new(BoxShapesDemo::new()),
        PG_SYS_HEADLESS_FORMS => AnyView::new(HeadlessFormsDemo::new()),
        PG_SYS_MODULE_AI => AnyView::new(modules::ai::ModuleAiDemo::new()),
        PG_SYS_DOCKED_SHEET => AnyView::new(DockedSheetDemo::new()),
        PG_SYS_SIDEBAR_GLIDE => AnyView::new(SidebarGlideDemo::new()),
        PG_SYS_ROUNDED_DRAWER => AnyView::new(RoundedDrawerDemo::new()),
        PG_SYS_FADING_SCROLL_EDGES => AnyView::new(FadingScrollEdgesDemo::new()),
        PG_SYS_COLLECTION => AnyView::new(CollectionDemo::new()),
        PG_SYS_MEDIA_HEADER => AnyView::new(MediaHeaderDemo::new()),
        PG_SYS_ROUNDED_BORDERS => AnyView::new(RoundedBordersDemo::new()),
        PG_SYS_DOCK_LAYOUT => AnyView::new(DockLayoutDemo::new()),
        PG_SYS_UNDERLINES => AnyView::new(UnderlinesDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_systems", |reg| {
            nativeview_checkbox_web::register(reg);
            nativeview_slider_web::register(reg);
            nativeview_progress_web::register(reg);
            nativeview_context_menu_web::register(reg);
        });
        let _ = cx;
    }
);

/// Build a fresh [`PlaygroundRegistry`] containing all interactive docs demos.
pub fn build_playground_registry() -> PlaygroundRegistry {
    let mut reg = PlaygroundRegistry::new();

    reg.register_split(
        PlaygroundMeta::new("ui-components", "Project settings", UI_COMPONENTS_SOURCE)
            .with_description(
                "A settings card with an input, switch, save toast, and delete confirmation dialog.",
            )
            .with_default_height(320),
        || pg_systems_split(PG_SYS_UI_COMPONENTS),
    );

    reg.register_split(
        PlaygroundMeta::new("docked-sheet", "Docked compose sheet", docked_sheet_source())
            .with_description(
                "An inbox card with a compose sheet that docks into a bottom bar and reopens with its draft intact.",
            )
            .with_default_height(340),
        || pg_systems_split(PG_SYS_DOCKED_SHEET),
    );

    reg.register_split(
        PlaygroundMeta::new("rounded-drawer", "Rounded drawer", rounded_drawer_source())
            .with_description(
                "A sharing card inside a rounded screen frame that opens a floating bottom or side drawer matched to the display corners.",
            )
            .with_default_height(380),
        || pg_systems_split(PG_SYS_ROUNDED_DRAWER),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "fading-scroll-edges",
            "Fading scroll edges",
            fading_scroll_edges_source(),
        )
        .with_description(
            "A scrollable tab bar and vertical activity list fading directly into solid, gradient, and patterned surfaces in LTR and RTL layouts.",
        )
        .with_default_height(420),
        || pg_systems_split(PG_SYS_FADING_SCROLL_EDGES),
    );

    reg.register_split(
        PlaygroundMeta::new("dock-layout", "Docking workspace", dock_layout_source())
            .with_description("Panels that people drag beside each other, resize, fold to a spine, and maximize.")
            .with_default_height(420),
        || pg_systems_split(PG_SYS_DOCK_LAYOUT),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "rounded-borders",
            "Rounded borders and accent stripes",
            rounded_borders_source(),
        )
        .with_description(
            "Cards with a border on one or two edges, and one with an accent stripe, with straight or curved borders, both corner shapes and both layout directions.",
        )
        .with_default_height(240),
        || pg_systems_split(PG_SYS_ROUNDED_BORDERS),
    );

    reg.register_split(
        PlaygroundMeta::new("underlines", "Underlines", underlines_source())
            .with_description(
                "A text with a link, and controls for the color, the thickness, the offset and the style of its underline.",
            )
            .with_default_height(260),
        || pg_systems_split(PG_SYS_UNDERLINES),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "media-header",
            "Dominant-color media header",
            media_header_source(),
        )
        .with_description(
            "A release header that derives a contrast-safe gradient wash from cover art across light, dark, high-contrast, and right-to-left layouts.",
        )
        .with_default_height(340),
        || pg_systems_split(PG_SYS_MEDIA_HEADER),
    );

    reg.register_split(
        PlaygroundMeta::new("collection-view", "Orders as a table, list, or board", collection_source())
            .with_description(
                "Orders grouped by status. Edit a cell, sort by a header, select a range, or make the page narrow to get a list.",
            )
            .with_default_height(480),
        || pg_systems_split(PG_SYS_COLLECTION),
    );

    reg.register_split(
        PlaygroundMeta::new("sidebar-glide", "Gliding sidebar and hover indicator", SIDEBAR_GLIDE_SOURCE)
            .with_description(
                "A collapsible workspace sidebar whose active selection and hover highlights glide across top-level rows, nested subgroups, and sub-tabs.",
            )
            .with_default_height(460),
        || pg_systems_split(PG_SYS_SIDEBAR_GLIDE),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "native-controls",
            "Native OS controls",
            NATIVE_CONTROLS_SOURCE,
        )
        .with_description(
            "Buttons, switches, checkboxes, sliders, progress bars, steppers, selects, segmented controls, and date, time, and color pickers.",
        )
        .with_default_height(560),
        || modules::pg_controls_split(modules::PG_CTRL_NATIVE_CONTROLS),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "virtual-list-100k",
            "Virtual list",
            VIRTUAL_LIST_SOURCE,
        )
        .with_description(
            "Windowed scrolling over large datasets with live filters and row jump controls.",
        )
        .with_default_height(300),
        || pg_systems_split(PG_SYS_VIRTUAL_LIST),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "router-sandbox",
            "Router sandbox",
            ROUTER_SANDBOX_SOURCE,
        )
        .with_description(
            "Push and pop routes, toggle auth redirect guards, switch tabs, and inspect history state.",
        )
        .with_default_height(260),
        || pg_systems_split(PG_SYS_ROUTER),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "canvas-draw1",
            "Vector canvas",
            CANVAS_DRAW1_SOURCE,
        )
        .with_description(
            "Switch scenes, palettes, and stroke widths on a vector drawing surface.",
        )
        .with_default_height(260),
        || modules::pg_visuals_split(modules::PG_VIS_CANVAS_DRAW1),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "crdt-simulator",
            "Offline sync",
            CRDT_SIMULATOR_SOURCE,
        )
        .with_description(
            "Edit two peers while offline and merge concurrent changes across registers, counters, and sets.",
        )
        .with_default_height(290),
        || pg_systems_split(PG_SYS_CRDT),
    );

    reg.register_split(
        PlaygroundMeta::new("box-shapes", "Shapes, cutouts, and clipping", BOX_SHAPES_SOURCE)
            .with_description(
                "Switch a card between corner cutouts, corner styles, edge notches, callouts, and rounded polygons with border and clipping toggles.",
            )
            .with_default_height(380),
        || pg_systems_split(PG_SYS_BOX_SHAPES),
    );

    #[cfg(feature = "devtools")]
    reg.register_split(
        PlaygroundMeta::new(
            "devtools-sandbox",
            "DevTools",
            DEVTOOLS_SANDBOX_SOURCE,
        )
        .with_description(
            "Inspect a live app, edit styles, review accessibility audits, and test runtime plugins.",
        )
        .with_default_height(600),
        pg_devtools_split,
    );

    reg.register_split(
        PlaygroundMeta::new(
            "theme-studio",
            "Theme studio",
            THEME_STUDIO_SOURCE,
        )
        .with_description(
            "Adjust skin, polarity, corner radius, accent color, density, and presentation policy with contrast readouts and Rust or TOML export.",
        )
        .with_default_height(640),
        pg_theme_studio_split,
    );

    reg.register_split(
        PlaygroundMeta::new(
            "headless-forms",
            "Headless form primitives",
            HEADLESS_FORMS_SOURCE,
        )
        .with_description(
            "Unstyled field, number input, PIN, tag, combobox, dropzone, and selection primitives with keyboard navigation and ARIA relations.",
        )
        .with_default_height(560),
        || pg_systems_split(PG_SYS_HEADLESS_FORMS),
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
