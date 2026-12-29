//! Layout and chrome shared by the horizontal and sidebar tab presentations.

use std::borrow::Cow;

use crate::{EdgeSwipeConfig, SplitBreakpoints, SplitSizeClass};

/// A visible mark and its corresponding assistive description.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TabBadge {
    /// No mark.
    #[default]
    None,
    /// Unread activity.
    Dot,
    /// Display up to 99, announce the exact count.
    Count(u32),
    /// A short, localized status.
    Text(Cow<'static, str>),
}

impl TabBadge {
    /// Compact visual text.
    pub fn label(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::None | Self::Count(0) => None,
            Self::Text(text) if text.trim().is_empty() => None,
            Self::Dot => Some("•".into()),
            Self::Count(n) if *n > 99 => Some("99+".into()),
            Self::Count(n) => Some(n.to_string().into()),
            Self::Text(text) => Some(Cow::Borrowed(text)),
        }
    }

    /// The uncapped status available to assistive technology.
    pub fn description(&self) -> Option<Cow<'_, str>> {
        self.description_with("New activity")
    }

    /// Use a localized description for a dot. Other badges retain their own text.
    pub fn description_with<'a>(&'a self, activity: &'a str) -> Option<Cow<'a, str>> {
        match self {
            Self::Count(n) if *n > 99 => Some(n.to_string().into()),
            Self::Dot => Some(Cow::Borrowed(activity)),
            _ => self.label(),
        }
    }
}

impl From<u32> for TabBadge {
    fn from(count: u32) -> Self {
        Self::Count(count)
    }
}

/// Horizontal tab bars can become a leading sidebar without changing the route tree.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TabBarAdaptation {
    /// Keep the requested placement at every width.
    #[default]
    Fixed,
    /// Move the same controls into a leading column.
    SidebarAdaptable {
        /// Minimum container width in logical pixels.
        breakpoint_px: f32,
    },
}

impl TabBarAdaptation {
    /// Resolve against the container, including split window layouts.
    pub fn is_sidebar(self, width: f32) -> bool {
        match self {
            Self::Fixed => false,
            Self::SidebarAdaptable { breakpoint_px } => {
                SplitBreakpoints::new(breakpoint_px, breakpoint_px).classify(width)
                    != SplitSizeClass::Compact
            }
        }
    }
}

/// Vertical scroll response of the bottom bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabBarMinimizeBehavior {
    /// Minimize when an accessory is present.
    #[default]
    Automatic,
    /// Keep the expanded layout.
    Never,
    /// Compact on sustained downward scrolling, expand when scrolling back.
    OnScrollDown,
}

/// Bottom accessory presentation. The accessory remains mounted across changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabBarAccessory {
    /// Full-size accessory.
    #[default]
    Expanded,
    /// Compact controls.
    Minimized,
    /// Temporarily removed from layout and accessibility.
    Hidden,
}

/// A directional hysteresis filter measured in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TabBarScroll {
    travel: f32,
    compact: bool,
}

impl TabBarScroll {
    /// Feed signed vertical displacement. Reversals unwind previous travel before triggering.
    pub fn scroll_by(&mut self, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        let threshold = EdgeSwipeConfig::new().drag_slop;
        self.travel = (self.travel + delta).clamp(0., threshold);
        if self.travel == threshold {
            self.compact = true;
        } else if self.travel == 0. {
            self.compact = false;
        }
    }

    /// Resolve the current presentation after applying keyboard and layout policy.
    pub fn accessory(&self, behavior: TabBarMinimizeBehavior, hidden: bool) -> TabBarAccessory {
        if hidden {
            TabBarAccessory::Hidden
        } else if self.compact && behavior != TabBarMinimizeBehavior::Never {
            TabBarAccessory::Minimized
        } else {
            TabBarAccessory::Expanded
        }
    }
}
