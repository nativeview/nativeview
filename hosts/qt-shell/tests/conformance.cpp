// The Qt Widgets runner of the host conformance spec ([INV:host-conformance-single-source]): a
// `ScriptedApp` replays each case's `NV02` frames into a shown `NvQtWidget`; the probe reads
// widget geometry, `QWidget::childAt`, synthesized mouse / key events, the widget's
// `QAccessibleInterface` and an offscreen `QWidget::render`.
#include "conformance_probe.hpp"

#include <nv/host/testing/host_conformance.generated.hpp>

#include <memory>

void nv_test_qt_conformance() {
  namespace conf = nv::host::conformance;
  const conf::Report report = nv::host::conformance::run("qt", [](const conf::Case& c) {
    return std::make_unique<nv::qt::test::QtConformanceProbe<conf::Suite>>(c);
  });
  NV_CHECK(report.print("qt"));
}
