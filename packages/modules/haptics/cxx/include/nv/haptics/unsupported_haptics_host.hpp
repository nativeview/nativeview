// Reusable honest `NvModStatus::Unsupported` Haptics host for platforms without tactile hardware.
#pragma once

#include <nv/haptics/HapticsHybridSpec.generated.hpp>

namespace nv::haptics {

/// Honest `NV_MOD_UNSUPPORTED` implementation of `HybridHapticsHost` for platforms without OS
/// haptics APIs (Linux GTK4/Qt, Windows Win32/Qt).
class UnsupportedHapticsHost final : public nv::hybrid::HybridHapticsHost {
 public:
  void impact(NvSurfaceToken /*surface*/, nv::hybrid::ImpactStyle /*style*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "haptics unsupported on this platform");
  }

  void notification(NvSurfaceToken /*surface*/, nv::hybrid::NotificationHaptic /*kind*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "haptics unsupported on this platform");
  }

  void selection(NvSurfaceToken /*surface*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "haptics unsupported on this platform");
  }

  void interaction(NvSurfaceToken /*surface*/, nv::hybrid::InteractionHaptic /*kind*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "haptics unsupported on this platform");
  }

  void prepare(NvSurfaceToken /*surface*/, nv::hybrid::HapticStyle /*style*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "haptics unsupported on this platform");
  }
};

}  // namespace nv::haptics
