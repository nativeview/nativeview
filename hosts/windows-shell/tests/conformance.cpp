// The Windows runner of the host conformance spec ([INV:host-conformance-single-source]): a
// `ScriptedApp` replays each case's `NV02` frames into a live `NvWinHostWindow`; the probe reads
// retained geometry, hit testing, Win32 pointer/key dispatch, live `IUIAutomation` COM semantics,
// and Direct2D pixels.
#include "conformance_probe.hpp"

#include <nv/host/testing/host_conformance.generated.hpp>

#include <memory>

void nv_test_win_conformance() {
  namespace conf = nv::host::conformance;
  const conf::Report report = nv::host::conformance::run("windows", [](const conf::Case& c) {
    return std::make_unique<nv::win::test::WinConformanceProbe<conf::Suite>>(c);
  });
  NV_CHECK(report.print("windows"));
}
