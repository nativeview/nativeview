#include <nv/haptics/windows/host.hpp>

#include "core.h"

#include <string>

static_assert(NV_HAPTICS_WIN_OK == NV_MOD_OK);
static_assert(NV_HAPTICS_WIN_UNSUPPORTED == NV_MOD_UNSUPPORTED);
static_assert(NV_HAPTICS_WIN_INVALID_ARG == NV_MOD_INVALID_ARG);
static_assert(NV_HAPTICS_WIN_IO_ERROR == NV_MOD_IO_ERROR);

namespace nv::haptics_win {

namespace {

void check_win_haptics_rc(const char* op, int32_t rc) {
  if (rc == NV_HAPTICS_WIN_OK) return;
  if (rc == NV_HAPTICS_WIN_UNSUPPORTED) {
    throw nv::host::DirectError(
        NV_MOD_UNSUPPORTED,
        std::string("Windows SimpleHapticsController unavailable for ") + op);
  }
  throw nv::host::DirectError(
      rc < 0 ? rc : NV_MOD_INTERNAL_ERROR,
      std::string("Windows haptics ") + op + " failed");
}

}  // namespace

std::optional<WaveformSpec> waveform_for_style(nv::hybrid::HapticStyle style) noexcept {
  NvHapticsWinWaveform raw{};
  if (!nv_haptics_win_waveform_for_style(static_cast<uint8_t>(style), &raw)) {
    return std::nullopt;
  }
  return WaveformSpec{raw.primary_waveform, raw.fallback_waveform, raw.intensity};
}

int32_t WinHapticsHost::bind_pen_pointer(uint32_t pointer_id) noexcept {
  return nv_haptics_win_bind_pen_pointer(pointer_id);
}

void WinHapticsHost::impact(NvSurfaceToken /*surface*/, nv::hybrid::ImpactStyle style) {
  check_win_haptics_rc("impact", nv_haptics_win_impact(static_cast<uint8_t>(style)));
}

void WinHapticsHost::notification(NvSurfaceToken /*surface*/, nv::hybrid::NotificationHaptic kind) {
  check_win_haptics_rc("notification", nv_haptics_win_notification(static_cast<uint8_t>(kind)));
}

void WinHapticsHost::selection(NvSurfaceToken /*surface*/) {
  check_win_haptics_rc("selection", nv_haptics_win_selection());
}

void WinHapticsHost::interaction(NvSurfaceToken /*surface*/, nv::hybrid::InteractionHaptic kind) {
  check_win_haptics_rc("interaction", nv_haptics_win_interaction(static_cast<uint8_t>(kind)));
}

void WinHapticsHost::prepare(NvSurfaceToken /*surface*/, nv::hybrid::HapticStyle style) {
  check_win_haptics_rc("prepare", nv_haptics_win_prepare(static_cast<uint8_t>(style)));
}

namespace {
struct HapticsWinAutoRegister {
  HapticsWinAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::HapticsProvider>(
        nv::hybrid::HapticsClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::HapticsProvider> {
          return std::make_shared<WinHapticsHost>();
        });
  }
};
const HapticsWinAutoRegister g_haptics_win_autoregister{};
}  // namespace

}  // namespace nv::haptics_win

extern "C" void nv_haptics_win_autoregister_anchor() noexcept {}
