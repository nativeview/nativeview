#include <nv/drag_out/provider.hpp>

#include <iostream>

namespace {
int fail(const char* expr) {
  std::cerr << "nv_drag_out_cxx_test failed: " << expr << "\n";
  return 1;
}

class StubDragOut final : public nv::drag_out::DragOutBase {
 public:
  explicit StubDragOut(NvDirectEventSink sink)
      : DragOutBase(sink, make_caps()) {}

  void startDrag(
      NvSurfaceToken,
      uint64_t,
      const nv::hybrid::DragOutRequest& req,
      std::function<void(int32_t, nv::hybrid::DragOutResult)> on_done) override {
    const uint32_t sid = allocate_session_id();
    emit_session(sid, nv::hybrid::DragOutPhase::Started, nv::hybrid::DragOperation::None, req.originX, req.originY);
    const auto op = (req.allowedOperations & nv::drag_out::kAllowCopy)
                        ? nv::hybrid::DragOperation::Copy
                        : nv::hybrid::DragOperation::Move;
    emit_session(sid, nv::hybrid::DragOutPhase::Ended, op, req.originX, req.originY);
    on_done(NV_MOD_OK, make_result(sid, op, false));
  }

 private:
  static nv::hybrid::DragOutCapabilities make_caps() {
    nv::hybrid::DragOutCapabilities c{};
    c.supportsDragOut = true;
    c.supportsFiles = true;
    c.supportsImages = true;
    c.supportsCustomPreview = true;
    c.supportsMultiItem = true;
    c.requiresPointerGesture = false;
    return c;
  }
};
}  // namespace

#define NV_CHECK(expr) \
  do {                 \
    if (!(expr)) return fail(#expr); \
  } while (0)

int main() {
  StubDragOut host({});
  const auto caps = host.capabilities({});
  NV_CHECK(caps.supportsDragOut);
  NV_CHECK(caps.supportsCustomPreview);
  NV_CHECK(!host.cancelDrag({}));
  std::cout << "nv_drag_out_cxx_test passed\n";
  return 0;
}
