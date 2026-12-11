//! The hosts that run the spec, where their runner lives, and every skip with its reason.

/// A host suite running the conformance cases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Host {
    SkiaShell,
    Macos,
    Gtk,
    Qt,
    Windows,
    AndroidJvm,
    Web,
    Tui,
}

impl Host {
    pub const ALL: [Self; 8] = [
        Self::SkiaShell,
        Self::Macos,
        Self::Gtk,
        Self::Qt,
        Self::Windows,
        Self::AndroidJvm,
        Self::Web,
        Self::Tui,
    ];

    /// Stable id (the generated runners take it as their argument).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::SkiaShell => "skia-shell",
            Self::Macos => "macos",
            Self::Gtk => "gtk",
            Self::Qt => "qt",
            Self::Windows => "windows",
            Self::AndroidJvm => "android-jvm",
            Self::Web => "web",
            Self::Tui => "tui",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|h| h.id() == id)
    }

    /// The host's one runner: a live file, or why it does not exist yet.
    #[must_use]
    pub const fn runner(self) -> Runner {
        RUNNERS[self as usize]
    }
}

// `RUNNERS` is indexed by discriminant: `Host::ALL` must list the hosts in declaration order.
const _: () = {
    let mut i = 0;
    while i < Host::ALL.len() {
        assert!(Host::ALL[i] as usize == i, "Host::ALL is out of declaration order");
        i += 1;
    }
};

/// Each host's runner, in declaration (= [`Host::ALL`]) order.
const RUNNERS: [Runner; Host::ALL.len()] = [
    Runner::Live("hosts/skia-shell/src/window/conformance_tests.rs"),
    Runner::Live("hosts/macos-shell/tests/conformance.mm"),
    Runner::Live("hosts/gtk-shell/tests/conformance.cpp"),
    Runner::Live("hosts/qt-shell/tests/conformance.cpp"),
    Runner::Live("hosts/windows-shell/tests/conformance.cpp"),
    Runner::Live("packages/backends/android/src/test/kotlin/io/github/nativeview/android/HostConformanceTest.kt"),
    Runner::Live("hosts/web-shell/e2e/conformance.mjs"),
    Runner::Live("hosts/tui-shell/tests/conformance.rs"),
];

/// Where a host's runner lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runner {
    /// Repository path of the runner file.
    Live(&'static str),
    /// Not landed yet (the invariant ratchets this list down to empty).
    Pending(&'static str),
}

/// One case a host does not run, and why.
#[derive(Debug, Clone, Copy)]
pub struct Skip {
    pub host: Host,
    pub case: &'static str,
    pub reason: &'static str,
}

/// Every skip. Codegen rejects an unknown case or a reason shorter than [`MIN_SKIP_REASON`].
pub const SKIPS: &[Skip] = &[];

pub const MIN_SKIP_REASON: usize = 24;

/// Ratchets ([INV:host-conformance-single-source]): `SKIPS.len()` and the pending runners must
/// equal these, so a new skip or a lost runner needs the ceiling raised in review, and removing
/// one must lower it in the same commit.
pub const SKIP_CEILING: usize = 0;
pub const PENDING_RUNNER_CEILING: usize = 0;

#[must_use]
pub fn skip_reason(host: Host, case: &str) -> Option<&'static str> {
    SKIPS.iter().find(|s| s.host == host && s.case == case).map(|s| s.reason)
}
