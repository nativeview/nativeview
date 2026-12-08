//! Data model for the CMake module catalog discovered from `packages/modules/*/Cargo.toml`.

use std::collections::BTreeMap;

/// Per-OS Direct-FFI host CMake target and registration snippet from
/// `[package.metadata.nativeview.direct_host.<os>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectHostOsBinding {
    /// Relative CMake subdirectory under `packages/modules/<cap>`.
    pub subdir: String,
    /// CMake guard target checked with `if(NOT TARGET ...)` before adding `subdir`.
    pub guard_target: String,
    /// Primary exported CMake library target linked into the host.
    pub target: String,
    /// Raw underlying CMake targets linked when building static/monolithic bundles.
    pub raw_targets: Vec<String>,
    /// C/C++ `#include` directive for the host header.
    pub include: String,
    /// Optional struct member declarations injected into the C++ host bundle.
    pub members: String,
    /// Optional event-sink wiring expression called during host setup.
    pub set_sink: String,
    /// Host-service registration call snippet.
    pub register: String,
    /// Optional per-surface activation call snippet.
    pub activate: String,
    /// Host-service unregistration/teardown call snippet.
    pub unregister: String,
    /// C++ pointer/reference type returned by the shared core accessor.
    pub core_accessor_type: String,
    /// C++ expression evaluating the shared core accessor.
    pub core_accessor_expr: String,
    /// `true` when this binding only applies to the Apple native host shell.
    pub apple_host_only: bool,
    /// `true` when a `windows` binding also compiles portably on non-Win32 hosts (`hosts/windows-shell` tests).
    pub portable: bool,
}

/// Discovered `[package.metadata.nativeview.direct_host]` entry for one capability module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectHostEntry {
    /// Module capability directory name under `packages/modules/` (e.g. `"clipboard"`).
    pub cap_dir: String,
    /// `snake_case` module identifier used in CMake variable and target names.
    pub snake: String,
    /// `true` when the module provides an OS-level `spec.rs` C header/library.
    pub os_spec: bool,
    /// Optional OS-first leaf routing category (`"pure_os"`, `"os_only"`, etc.).
    pub routing: Option<String>,
    /// `true` when linked into hosts by default without explicit `-DNV_MODULES=...`.
    pub default_os_link: bool,
    /// `true` when the module defines an Apple `nv::<snake>_apple` CMake target.
    pub apple_os_target: bool,
    /// `true` when the Apple OS target also builds on iOS (not macOS-only).
    pub apple_ios: bool,
    /// `true` when an extra Apple CMake subdirectory should be added.
    pub apple_extra_subdir: bool,
    /// Optional CMake guard target for `apple_extra_subdir`.
    pub apple_extra_guard: Option<String>,
    /// `true` when the host binding is opt-in via `-DNV_MODULES=...`.
    pub optional: bool,
    /// Optional shared core accessor identifier exposed to component plugins.
    pub core_accessor_name: Option<String>,
    /// Per-OS (`"apple"`, `"linux"`, `"windows"`) Direct-FFI host bindings.
    pub os_bindings: BTreeMap<String, DirectHostOsBinding>,
}

/// Per-backend (`apple`, `gtk`, `qt`, `windows`) native component plugin binding from
/// `[package.metadata.nativeview.component.<backend>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentBackendBinding {
    /// Relative CMake subdirectory under `packages/modules/<cap>`.
    pub subdir: String,
    /// Exported CMake plugin target linked into the host.
    pub target: String,
    /// Raw underlying CMake targets linked when building static/monolithic bundles.
    pub raw_targets: Vec<String>,
    /// Public C/C++/ObjC++ header exposing the plugin factory.
    pub header: String,
    /// `true` when the backend source requires Objective-C++ compilation.
    pub objc: bool,
    /// C++ factory function expression creating the component plugin instance.
    pub factory: String,
    /// Optional `core_accessor_name` argument forwarded from a paired Direct-FFI host.
    pub direct_host_arg: Option<String>,
}

/// Discovered `[package.metadata.nativeview.component]` entry for one capability module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentPluginEntry {
    /// Module capability directory name under `packages/modules/`.
    pub cap_dir: String,
    /// `snake_case` module identifier used in CMake variable and target names.
    pub snake: String,
    /// `true` when the component plugin is opt-in via `-DNV_MODULES=...`.
    pub optional: bool,
    /// Per-backend (`"apple"`, `"gtk"`, `"qt"`, `"windows"`) plugin bindings.
    pub backends: BTreeMap<String, ComponentBackendBinding>,
}

/// Two-part workspace module catalog rendered into `cxx/cmake/NvModuleCatalog.generated.cmake`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleCatalog {
    /// Discovered Direct-FFI OS/host module entries sorted by capability directory.
    pub direct_hosts: Vec<DirectHostEntry>,
    /// Discovered native component plugin entries sorted by capability directory.
    pub component_plugins: Vec<ComponentPluginEntry>,
}
