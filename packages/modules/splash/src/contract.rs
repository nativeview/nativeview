//! Shared splash configuration policy and exit/metrics contract rules.
//!
//! Every `hide` ingress and `metrics` egress passes through [`SplashRules`]
//! (`contract = "crate::SplashRules"`), guaranteeing identical duration/scale bounds and finite
//! geometry validation across Rust, Apple, Linux, Windows, Android, Web, and Dart leaves.

use std::cell::Cell;

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::NvModStatus;

use crate::spec::{SplashContract, SplashExit, SplashExitKind, SplashMetrics};

nativeview_abi::nv_policy! {
    /// Shared splash icon-sizing and exit-transition limits consumed by all host leaves
    /// (`nativeview_splash::contract`).
    pub policy SPLASH_POLICY = "splash" in PolicyHome::Module("splash"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/splash/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/splash/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/splash/android/src/main/java/io/github/nativeview/splash/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/splash/dart/lib/src/",
        },
    ];
    /// Default splash icon/logo width in density-independent pixels (`dp`).
    pub const DEFAULT_IMAGE_WIDTH_DP: u32 = 120;
    /// Minimum allowed splash icon/logo width in density-independent pixels (`dp`).
    pub const MIN_IMAGE_WIDTH_DP: u32 = 24;
    /// Maximum allowed splash icon/logo width in density-independent pixels (`dp`).
    pub const MAX_IMAGE_WIDTH_DP: u32 = 512;
    /// Default fade / scale-fade exit transition duration in milliseconds.
    pub const DEFAULT_EXIT_DURATION_MS: u32 = 240;
    /// Maximum allowed exit transition duration in milliseconds.
    pub const MAX_EXIT_DURATION_MS: u32 = 5_000;
    /// The unscaled `1.00x` exit scale, which is also the `scale_x1000` fixed-point denominator
    /// (`scale = scale_x1000 / EXIT_SCALE_IDENTITY_X1000`).
    pub const EXIT_SCALE_IDENTITY_X1000: u32 = 1_000;
    /// Default `ScaleFade` exit target scale factor multiplied by 1000 (`1.08x`).
    pub const DEFAULT_EXIT_SCALE_X1000: u32 = 1_080;
    /// Minimum allowed `ScaleFade` exit target scale factor multiplied by 1000 (`0.50x`).
    pub const MIN_EXIT_SCALE_X1000: u32 = 500;
    /// Maximum allowed `ScaleFade` exit target scale factor multiplied by 1000 (`3.00x`).
    pub const MAX_EXIT_SCALE_X1000: u32 = 3_000;
}

nativeview_abi::nv_policy! {
    /// [`SplashExitKind`] wire discriminants for the hosts that receive the exit kind as a raw
    /// integer instead of a generated hybrid enum: the C state machine (`NV_EXIT_KIND_*`), the
    /// Android Java host (JNI `kindRaw`), and the browser host. Dart and Swift switch on their
    /// generated `SplashExitKind` enums instead.
    pub policy SPLASH_EXIT_KIND_POLICY = "splash-exit-kind" in PolicyHome::Module("splash"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/splash/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/splash/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/splash/android/src/main/java/io/github/nativeview/splash/",
        },
    ];
    /// Wire discriminant for [`SplashExitKind::Instant`].
    pub const EXIT_KIND_INSTANT: u32 = 1;
    /// Wire discriminant for [`SplashExitKind::Fade`].
    pub const EXIT_KIND_FADE: u32 = 2;
    /// Wire discriminant for [`SplashExitKind::ScaleFade`].
    pub const EXIT_KIND_SCALE_FADE: u32 = 3;
}

const _: () = {
    assert!(EXIT_KIND_INSTANT == SplashExitKind::Instant as u32);
    assert!(EXIT_KIND_FADE == SplashExitKind::Fade as u32);
    assert!(EXIT_KIND_SCALE_FADE == SplashExitKind::ScaleFade as u32);
};

/// Canonical DOM element ID for the web splash overlay node (`#nv-splash`).
pub const WEB_OVERLAY_ELEMENT_ID: &str = "nv-splash";

/// Validates a splash icon/logo width in density-independent pixels (`dp`) with zero allocations.
///
/// Requires `width_dp` to lie within `MIN_IMAGE_WIDTH_DP..=MAX_IMAGE_WIDTH_DP` (`24..=512`).
#[inline]
pub const fn validate_image_width_dp(width_dp: u32) -> Result<u32, NvModStatus> {
    if width_dp < MIN_IMAGE_WIDTH_DP || width_dp > MAX_IMAGE_WIDTH_DP {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(width_dp)
}

/// Validates a [`SplashExit`] transition descriptor with zero heap allocations on both valid and
/// error paths.
///
/// Enforces:
/// - `duration_ms <= MAX_EXIT_DURATION_MS` (`5_000` ms).
/// - For [`SplashExitKind::Instant`]: `duration_ms == 0`.
/// - For [`SplashExitKind::Fade`]: `duration_ms <= MAX_EXIT_DURATION_MS`.
/// - For [`SplashExitKind::ScaleFade`]: `duration_ms <= MAX_EXIT_DURATION_MS` and
///   `MIN_EXIT_SCALE_X1000 <= scale_x1000 <= MAX_EXIT_SCALE_X1000` (`500..=3000`).
#[inline]
pub const fn validate_splash_exit(exit: &SplashExit) -> Result<(), NvModStatus> {
    if exit.duration_ms > MAX_EXIT_DURATION_MS {
        return Err(NvModStatus::InvalidArg);
    }
    match exit.kind {
        SplashExitKind::Instant => {
            if exit.duration_ms != 0 {
                return Err(NvModStatus::InvalidArg);
            }
            Ok(())
        }
        SplashExitKind::Fade => Ok(()),
        SplashExitKind::ScaleFade => {
            if exit.scale_x1000 < MIN_EXIT_SCALE_X1000 || exit.scale_x1000 > MAX_EXIT_SCALE_X1000 {
                return Err(NvModStatus::InvalidArg);
            }
            Ok(())
        }
    }
}

/// Validates [`SplashMetrics`] geometry with zero heap allocations on both valid and error paths.
///
/// Enforces that all six coordinates/dimensions are finite (`!is_nan() && !is_infinite()`) and
/// that `icon_width`, `icon_height`, `viewport_width`, and `viewport_height` are non-negative.
#[inline]
pub const fn validate_splash_metrics(metrics: &SplashMetrics) -> Result<(), NvModStatus> {
    if !metrics.icon_x.is_finite()
        || !metrics.icon_y.is_finite()
        || !metrics.icon_width.is_finite()
        || !metrics.icon_height.is_finite()
        || !metrics.viewport_width.is_finite()
        || !metrics.viewport_height.is_finite()
    {
        return Err(NvModStatus::InvalidArg);
    }
    if metrics.icon_width < 0.0
        || metrics.icon_height < 0.0
        || metrics.viewport_width < 0.0
        || metrics.viewport_height < 0.0
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

thread_local! {
    static IN_CONTRACT_SCOPE: Cell<bool> = const { Cell::new(false) };
}

struct ContractScopeGuard(bool);

impl ContractScopeGuard {
    #[inline]
    fn enter() -> Self {
        let prev = IN_CONTRACT_SCOPE.with(|flag| flag.replace(true));
        Self(prev)
    }
}

impl Drop for ContractScopeGuard {
    #[inline]
    fn drop(&mut self) {
        IN_CONTRACT_SCOPE.with(|flag| flag.set(self.0));
    }
}

/// Returns `true` when executing inside a [`SplashRules`] contract hook on this thread, allowing
/// backend implementations to skip redundant second-pass validation.
#[inline]
pub fn is_in_splash_contract_scope() -> bool {
    IN_CONTRACT_SCOPE.with(Cell::get)
}

/// Validates `exit` unless the current thread is already inside [`SplashRules::hide`].
#[inline]
pub fn validate_splash_exit_if_unchecked(exit: &SplashExit) -> Result<(), NvModStatus> {
    if is_in_splash_contract_scope() {
        Ok(())
    } else {
        validate_splash_exit(exit)
    }
}

/// Spec contract (`contract = "crate::SplashRules"`): enforces single-source exit-transition and
/// metrics validation across all platform leaves and in-process callers.
#[derive(Debug, Clone, Copy, Default)]
pub struct SplashRules;

impl SplashContract for SplashRules {
    #[inline]
    fn hide(
        exit: SplashExit,
        mut next: impl FnMut(SplashExit) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        validate_splash_exit_if_unchecked(&exit)?;
        let _guard = ContractScopeGuard::enter();
        next(exit)
    }

    #[inline]
    fn metrics(
        mut next: impl FnMut() -> Result<SplashMetrics, NvModStatus>,
    ) -> Result<SplashMetrics, NvModStatus> {
        let metrics = next()?;
        validate_splash_metrics(&metrics)?;
        Ok(metrics)
    }
}
