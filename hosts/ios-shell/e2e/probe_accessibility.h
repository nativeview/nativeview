#pragma once

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import <UIKit/UIKit.h>
#include <string>

namespace nv::ios::e2e {

/// Checks what VoiceOver can reach in the lines of trees and lists. Leaves the reason in `outFailReason`.
bool run_accessibility_probe(UIWindow *window, std::string &outFailReason);

}  // namespace nv::ios::e2e

#endif
