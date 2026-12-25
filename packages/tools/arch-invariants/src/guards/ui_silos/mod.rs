//! UI silo unification guards (`[INV:ui-components-public-imports]` and
//! `[INV:zero-embedded-component-templates]`).

pub mod baseline;
pub mod cli_templates;
mod crate_graph;
pub mod public_imports;

pub use baseline::{UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST, UI_PUBLIC_IMPORTS_BASELINE_FILE};
pub use cli_templates::{
    check_zero_embedded_component_templates, check_zero_embedded_component_templates_in,
};
pub use public_imports::{
    check_ui_components_public_imports, check_ui_components_public_imports_in, PublicImportsReport,
};
