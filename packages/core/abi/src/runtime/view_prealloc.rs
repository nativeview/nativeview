//! Default idle-time native view preallocation budgets ([`VIEW_PREALLOC_POLICY`], `nv_policy!`).

use crate::policy::{PolicyConsumer, PolicyHome, PolicyLang};

crate::nv_policy! {
    /// Bounded idle-time native view preallocation defaults shared by C++ (`host-cxx`) and
    /// JVM/Android (`host-java`) hosts.
    pub policy VIEW_PREALLOC_POLICY = "view-prealloc" in PolicyHome::Core, consumers [
        PolicyConsumer { lang: PolicyLang::C, path: "packages/core/host-cxx/include/nv/host/view_prealloc.hpp" },
        PolicyConsumer { lang: PolicyLang::Java, path: "packages/core/host-java/src/main/java/io/github/nativeview/host/IdlePreallocPlanner.java" },
    ];
    /// Maximum preallocated container views kept in the idle pool per surface.
    pub const VIEW_PREALLOC_MAX_CONTAINERS: usize = 16;
    /// Maximum preallocated text views kept in the idle pool per surface.
    pub const VIEW_PREALLOC_MAX_TEXTS: usize = 16;
    /// Maximum preallocated scroll views kept in the idle pool per surface.
    pub const VIEW_PREALLOC_MAX_SCROLLS: usize = 4;
    /// Minimum remaining inter-frame slack (ns) required before preallocating another view.
    pub const VIEW_PREALLOC_MIN_IDLE_SLACK_NS: u64 = 3_000_000;
    /// Maximum views preallocated within a single main-thread idle slice.
    pub const VIEW_PREALLOC_MAX_ITEMS_PER_SLICE: u32 = 2;
}
