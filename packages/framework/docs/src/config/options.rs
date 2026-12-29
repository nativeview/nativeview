//! Embedding, shell chrome, and white-label branding configuration for `nativeview-docs`.

use crate::route::DocsRoute;

/// Embedding options controlling which root providers and chrome [`crate::DocsShell`] owns.
///
/// Standalone docs apps use [`Self::standalone`] (the default). Host applications embedding docs
/// inside an existing `ThemeProvider` / `FocusScopeProvider` / `ShortcutProvider` tree use
/// [`Self::embedded`] so `DocsShell` never overwrites the surrounding app's providers or mounts
/// conflicting theme controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocsShellOptions {
    /// Wrap the shell in `FocusScopeProvider`, `PresentationPolicyProvider`, and `ShortcutProvider`.
    pub provide_root_providers: bool,
    /// Inherit the enclosing host app's `ThemeProvider` instead of mounting a docs-owned one.
    pub inherit_theme: bool,
    /// Render the sticky top [`crate::DocsNavbar`] and its hairline separator.
    pub show_navbar: bool,
    /// Render the workbench popover button in the navbar (disabled by default in embedded mode
    /// when the surrounding host app owns appearance/theme controls).
    pub show_workbench: bool,
    /// Render the desktop left navigation sidebar and mobile drawer.
    pub show_sidebar: bool,
    /// Render the right-hand "On This Page" table of contents column on wide viewports.
    pub show_toc: bool,
}

/// Alias for [`DocsShellOptions`].
pub type DocsShellConfig = DocsShellOptions;

impl Default for DocsShellOptions {
    fn default() -> Self {
        Self::standalone()
    }
}

impl DocsShellOptions {
    /// Full standalone documentation site shell (default).
    #[must_use]
    pub const fn standalone() -> Self {
        Self {
            provide_root_providers: true,
            inherit_theme: false,
            show_navbar: true,
            show_workbench: true,
            show_sidebar: true,
            show_toc: true,
        }
    }

    /// Embeddable shell preset inheriting the host app's root providers and theme.
    #[must_use]
    pub const fn embedded() -> Self {
        Self {
            provide_root_providers: false,
            inherit_theme: true,
            show_navbar: true,
            show_workbench: false,
            show_sidebar: true,
            show_toc: true,
        }
    }

    /// Returns `true` when configured for embedded mounting (inherits host theme and root
    /// providers rather than claiming standalone ones).
    #[must_use]
    pub const fn is_embedded(&self) -> bool {
        !self.provide_root_providers && self.inherit_theme
    }

    /// Controls whether the top navbar is rendered inside the shell.
    #[must_use]
    pub const fn with_navbar(mut self, show: bool) -> Self {
        self.show_navbar = show;
        self
    }

    /// Controls whether the shell inherits the host's `ThemeProvider`.
    #[must_use]
    pub const fn with_inherit_theme(mut self, inherit: bool) -> Self {
        self.inherit_theme = inherit;
        self
    }

    /// Controls whether the shell mounts standalone root focus/presentation/shortcut providers.
    #[must_use]
    pub const fn with_root_providers(mut self, provide: bool) -> Self {
        self.provide_root_providers = provide;
        self
    }

    /// Controls whether the navbar workbench popover is shown.
    #[must_use]
    pub const fn with_workbench(mut self, show: bool) -> Self {
        self.show_workbench = show;
        self
    }

    /// Controls whether the desktop sidebar and mobile navigation drawer are mounted.
    #[must_use]
    pub const fn with_sidebar(mut self, show: bool) -> Self {
        self.show_sidebar = show;
        self
    }

    /// Controls whether the desktop "On This Page" table of contents column is mounted.
    #[must_use]
    pub const fn with_toc(mut self, show: bool) -> Self {
        self.show_toc = show;
        self
    }
}

/// White-label branding and chrome customization decoupling embedded docs from Native View-specific
/// home links and companion handoff copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsBranding {
    /// Target route navigated to when pressing the navbar brand link (`None` defaults to `"/"`).
    pub home_route: Option<DocsRoute>,
    /// Whether the workbench renders the Companion app handoff & QR section when `site_url` is set.
    /// Defaults to `true` for standalone sites and `false` for [`Self::embedded`].
    pub show_companion_handoff: bool,
    /// Optional app name replacing `"Native View"` in companion handoff labels.
    pub companion_app_name: Option<String>,
}

impl Default for DocsBranding {
    fn default() -> Self {
        Self::standalone()
    }
}

impl DocsBranding {
    /// Standalone branding defaults (brand link to `"/"`, companion handoff enabled when `site_url`
    /// is configured).
    #[must_use]
    pub const fn standalone() -> Self {
        Self {
            home_route: None,
            show_companion_handoff: true,
            companion_app_name: None,
        }
    }

    /// Neutral embedded branding defaults with no Native View companion chrome.
    #[must_use]
    pub const fn embedded() -> Self {
        Self {
            home_route: None,
            show_companion_handoff: false,
            companion_app_name: None,
        }
    }

    /// Sets the target route navigated to when clicking the navbar brand mark.
    #[must_use]
    pub fn with_home_route(mut self, route: impl Into<DocsRoute>) -> Self {
        self.home_route = Some(route.into());
        self
    }

    /// Enables or disables the Companion handoff section in the workbench popover.
    #[must_use]
    pub const fn with_companion_handoff(mut self, show: bool) -> Self {
        self.show_companion_handoff = show;
        self
    }

    /// Overrides the companion application display name (defaults to `"Native View"`).
    #[must_use]
    pub fn with_companion_app_name(mut self, name: impl Into<String>) -> Self {
        self.companion_app_name = crate::non_blank(name);
        self
    }

    /// Resolved companion display name (`"Native View"` when unset).
    #[must_use]
    pub fn companion_display_name(&self) -> &str {
        self.companion_app_name.as_deref().unwrap_or("Native View")
    }
}
