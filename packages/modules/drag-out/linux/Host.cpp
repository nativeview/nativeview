#include <nv/drag_out/provider.hpp>

namespace nv::drag_out {

// Headless Linux fallback when neither GTK4 nor Qt 6 display toolkit is linked.
class LinuxFallbackDragOut final : public DragOutBase {
 public:
  explicit LinuxFallbackDragOut(NvDirectEventSink sink) : DragOutBase(sink, {}) {}

  void startDrag(
      NvSurfaceToken,
      uint64_t,
      const hybrid::DragOutRequest&,
      std::function<void(int32_t, hybrid::DragOutResult)> on_done) override {
    on_done(NV_MOD_UNSUPPORTED, {});
  }
};

std::unique_ptr<hybrid::DragOutProvider> make_linux_host(NvDirectEventSink sink) {
  return std::make_unique<LinuxFallbackDragOut>(sink);
}

}  // namespace nv::drag_out
