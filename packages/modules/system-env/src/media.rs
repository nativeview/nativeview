//! Native projections of CSS media queries onto retained environment snapshots.

use crate::{ColorScheme, ContrastLevel, ThemeSnapshot};
use nativeview_host_services::{TypedEventBus, TypedEventSubscription};
use nativeview_tables::media::{MediaEnv, MediaQuery, px_range_matches};
use std::sync::{Arc, Mutex};

/// A CSS query list evaluated against native theme and viewport changes.
/// Supports comma alternatives, `not`, `only`, `and`, screen/print, viewport
/// dimensions (px), orientation, pointer, forced colors, accessibility
/// preferences, color scheme and resolution (dpi/dppx). Unsupported branches
/// do not match. On Web use the browser leaf's `match_media` for full CSS.
#[derive(Clone, Debug)]
pub struct MediaProbe(String);

/// Prepares a query once. Evaluation borrows its text and allocates nothing.
pub fn match_media(query: &str) -> MediaProbe {
    let mut normalized = String::with_capacity(query.len());
    for word in query.split_ascii_whitespace() {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(word);
    }
    normalized.make_ascii_lowercase();
    MediaProbe(normalized)
}

impl MediaProbe {
    /// Evaluates a point-in-time environment. The OS snapshot owns preferences,
    /// while the surface supplies geometry and input modality.
    pub fn matches(&self, env: &MediaEnv, theme: &ThemeSnapshot) -> bool {
        self.0.is_empty()
            || self
                .0
                .split(',')
                .any(|branch| expression(branch.trim(), env, theme, 0) == Some(true))
    }

    /// Delivers the initial match, then only transitions. Publish the surface's
    /// `MediaEnv` to the same bus as `SystemEnvBridge` on viewport/input changes.
    pub fn subscribe<'a>(
        &self,
        bus: &'a TypedEventBus,
        callback: impl Fn(bool) + Send + Sync + 'static,
    ) -> MediaSubscription<'a> {
        let probe = self.clone();
        #[derive(Default)]
        struct Delivery {
            latest: Option<bool>,
            pending: usize,
            delivering: bool,
        }
        let state_lock = Mutex::new(Delivery::default());
        let update = Arc::new(move |bus: &TypedEventBus| {
            let mut state = state_lock.lock().unwrap_or_else(|e| e.into_inner());
            // Notifications are wakeups: concurrent publishers can reach us out
            // of order. Always read current retained values under the same lock.
            let env = bus
                .retained::<MediaEnv>()
                .as_deref()
                .copied()
                .unwrap_or_default();
            let theme = bus
                .retained::<ThemeSnapshot>()
                .as_deref()
                .copied()
                .unwrap_or_default();
            let mut value = probe.matches(&env, &theme);
            if state.latest.replace(value) == Some(value) {
                return;
            }
            if state.delivering {
                // Deduplicated boolean transitions alternate, so only a count
                // is required even if a callback publishes another snapshot.
                state.pending += 1;
                return;
            }
            state.delivering = true;
            loop {
                drop(state);
                callback(value);
                state = state_lock.lock().unwrap_or_else(|e| e.into_inner());
                if state.pending == 0 {
                    state.delivering = false;
                    break;
                }
                state.pending -= 1;
                value = !value;
            }
        });
        let on_env = update.clone();
        let on_theme = update.clone();
        let mut subscription = MediaSubscription {
            bus,
            ids: [None, None],
        };
        subscription.ids[0] =
            Some(bus.subscribe_with_bus::<MediaEnv, _>(false, move |bus, _| on_env(bus)));
        subscription.ids[1] =
            Some(bus.subscribe_with_bus::<ThemeSnapshot, _>(false, move |bus, _| on_theme(bus)));
        update(bus);
        subscription
    }
}

/// Keeps the underlying native subscriptions alive until dropped.
#[must_use]
pub struct MediaSubscription<'a> {
    bus: &'a TypedEventBus,
    ids: [Option<TypedEventSubscription>; 2],
}

impl Drop for MediaSubscription<'_> {
    fn drop(&mut self) {
        for id in self.ids.into_iter().flatten() {
            self.bus.unsubscribe(id);
        }
    }
}

fn expression(input: &str, env: &MediaEnv, theme: &ThemeSnapshot, depth: usize) -> Option<bool> {
    if depth > 32 {
        return None;
    }
    let negate = input.starts_with("not ");
    let mut rest = input
        .strip_prefix("not ")
        .or_else(|| input.strip_prefix("only "))
        .unwrap_or(input);
    let mut result = true;
    loop {
        let mut level = 0usize;
        let mut split = None;
        for (i, ch) in rest.char_indices() {
            match ch {
                '(' => level += 1,
                ')' => level = level.checked_sub(1)?,
                ' ' if level == 0 && rest[i..].starts_with(" and ") => {
                    split = Some(i);
                    break;
                }
                _ => {}
            }
        }
        if level != 0 {
            return None;
        }
        let term = &rest[..split.unwrap_or(rest.len())];
        let inner = term
            .strip_prefix('(')
            .and_then(|v| v.strip_suffix(')'))
            .map(str::trim);
        result &= if let Some(sub) = inner.filter(|v| v.contains('(')) {
            expression(sub, env, theme, depth + 1)?
        } else {
            test(term, env, theme)?
        };
        if let Some(index) = split {
            rest = &rest[index + 5..];
        } else {
            break;
        }
    }
    Some(result != negate)
}

fn test(term: &str, env: &MediaEnv, theme: &ThemeSnapshot) -> Option<bool> {
    match term {
        "all" => return Some(true),
        "screen" => return Some(!env.is_print),
        "print" => return Some(env.is_print),
        _ => {}
    }
    let feature = term.strip_prefix('(')?.strip_suffix(')')?.trim();
    let Some((key, value)) = feature.split_once(':') else {
        return Some(match feature {
            "prefers-reduced-motion" => theme.reduced_motion,
            "prefers-reduced-transparency" => theme.reduced_transparency,
            "prefers-contrast" => theme.contrast == ContrastLevel::High,
            "forced-colors" => env.forced_colors,
            "pointer" | "any-pointer" | "orientation" | "prefers-color-scheme" => true,
            "width" => env.width_pt > 0.,
            "height" => env.height_pt > 0.,
            "resolution" => theme.scale_factor() > 0.,
            _ => return None,
        });
    };
    let (key, value) = (key.trim(), value.trim());
    Some(match (key, value) {
        ("prefers-color-scheme", "dark") => theme.color_scheme == Some(ColorScheme::Dark),
        ("prefers-color-scheme", "light") => theme.color_scheme != Some(ColorScheme::Dark),
        ("prefers-contrast", "more") => theme.contrast == ContrastLevel::High,
        ("prefers-contrast", "no-preference") => theme.contrast == ContrastLevel::Standard,
        ("prefers-reduced-motion", "reduce") => theme.reduced_motion,
        ("prefers-reduced-motion", "no-preference") => !theme.reduced_motion,
        ("prefers-reduced-transparency", "reduce") => theme.reduced_transparency,
        ("prefers-reduced-transparency", "no-preference") => !theme.reduced_transparency,
        ("orientation", "portrait") => MediaQuery::portrait().matches(env),
        ("orientation", "landscape") => MediaQuery::landscape().matches(env),
        ("forced-colors", "active") => env.forced_colors,
        ("forced-colors", "none") => !env.forced_colors,
        ("pointer" | "any-pointer", "coarse") => env.coarse_pointer,
        ("pointer" | "any-pointer", "fine") => !env.coarse_pointer,
        _ => {
            let feature = key
                .strip_prefix("min-")
                .or_else(|| key.strip_prefix("max-"))
                .unwrap_or(key);
            let (actual, number) = match feature {
                "width" => (env.width_pt, value.strip_suffix("px")?),
                "height" => (env.height_pt, value.strip_suffix("px")?),
                "resolution" if value.ends_with("dpi") => {
                    (theme.scale_factor() * 96., value.strip_suffix("dpi")?)
                }
                "resolution" => (theme.scale_factor(), value.strip_suffix("dppx")?),
                _ => return None,
            };
            let target = number.parse::<f32>().ok()?;
            if !target.is_finite() || target < 0. {
                return None;
            }
            if key.starts_with("min-") {
                actual >= target
            } else if key.starts_with("max-") {
                if feature != "resolution" && target.fract() == 0. && target <= f32::from(u16::MAX)
                {
                    px_range_matches(actual, None, Some(target as u16))
                } else {
                    actual <= target
                }
            } else {
                actual == target
            }
        }
    })
}
