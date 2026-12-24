//! Cross-framework surface hierarchy, environment/theme cascading, and lifecycle orchestration.

mod env;
mod orchestrator;
mod types;

pub use orchestrator::SurfaceOrchestrator;
pub use nativeview_abi::{SafeAreaEdges, SafeAreaInsets};
pub use types::{
    ColorScheme, ContrastLevel, EnvironmentOverrides, FrameworkKind, LifecycleState,
    SurfaceDescriptor, SurfaceEnvironment, SurfaceEvent, SurfaceRecord,
    TeardownRecord, ThemeContext,
};
