#pragma once

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import <Foundation/Foundation.h>
#include <cstdint>

@class RCTNvComponentView;

namespace nv::ios::e2e {

/// Returns `true` when `NV_IOS_E2E_PROBE=1` or `--e2e-probe` is active.
bool is_probe_enabled() noexcept;

/// Runs the deterministic UIKit + `libnv_runtime` + `DemoApp` E2E verification on the live
/// iOS Simulator surface, invokes `teardownBlock`, writes a structured JSON pass/fail marker,
/// and terminates cleanly with exit code 0 (pass) or 1 (fail).
void run_probe(RCTNvComponentView *componentView,
               uint32_t surfaceId,
               void (^teardownBlock)(void)) noexcept;

}  // namespace nv::ios::e2e

#endif
