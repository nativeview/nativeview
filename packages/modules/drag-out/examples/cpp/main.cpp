#include <nv/drag_out/DragOutHybridSpec.generated.hpp>

int main() {
  // #region start
  nv::hybrid::DragOutClient drag;
  nv::hybrid::DragOutItem item{};
  item.kind = nv::hybrid::DragItemKind::File;
  item.mimeType = "application/pdf";
  item.text = "/tmp/report.pdf";
  item.filename = "report.pdf";
  nv::hybrid::DragOutRequest req{};
  req.items = {item};
  req.allowedOperations = 7;
  req.originX = 24.0f;
  req.originY = 24.0f;
  (void)drag.start_drag(req, [](auto) {});
  // #endregion start
  return 0;
}
