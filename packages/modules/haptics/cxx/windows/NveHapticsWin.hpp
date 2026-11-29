// Win32 Direct-FFI Haptics host leaf (honest `NveModStatus::Unsupported`).
#pragma once

#include <nve/haptics/unsupported_haptics.hpp>

namespace nve::haptics_win {

using WinHapticsHost = nve::haptics_cxx::UnsupportedHapticsHost;

}  // namespace nve::haptics_win
