#pragma once

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import <UIKit/UIKit.h>
#include <string>

namespace nv::ios::e2e {

/// A finger that presses outside of a text field ends the edit, on real UIKit fields. `true` when the text-input module is
/// not linked.
bool run_press_focus_probe(UIWindow *window, std::string &outFailReason);

}  // namespace nv::ios::e2e

#endif
