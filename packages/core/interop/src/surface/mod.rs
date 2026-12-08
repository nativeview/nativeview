//! Cross-framework surface hierarchy, environment/theme cascading, and lifecycle orchestration.

mod env;
mod orchestrator;
mod safe_area;
mod types;

pub use orchestrator::SurfaceOrchestrator;
pub use safe_area::{SafeAreaEdges, SafeAreaInsets};
pub use types::{
    ColorScheme, ContrastLevel, EnvironmentOverrides, FrameworkKind, LifecycleState,
    SurfaceDescriptor, SurfaceEnvironment, SurfaceEvent, SurfaceRecord,
    TeardownRecord, ThemeContext,
};
