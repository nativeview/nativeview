// Qt 6 Direct-FFI Haptics host leaf (macOS `NSHapticFeedbackManager`; honest `Unsupported` on Linux/Windows).
#pragma once

#include <nve/haptics/HapticsHybridSpec.generated.hpp>

namespace nve::haptics_qt {

class QtHapticsHost final : public nve::hybrid::HybridHapticsHost {
 public:
  QtHapticsHost() = default;
  ~QtHapticsHost() override = default;

  void impact(NveSurfaceToken surface, nve::hybrid::ImpactStyle style) override;
  void notification(NveSurfaceToken surface, nve::hybrid::NotificationHaptic kind) override;
  void selection(NveSurfaceToken surface) override;
};

}  // namespace nve::haptics_qt
