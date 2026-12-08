// The GTK runner of the host conformance spec ([INV:host-conformance-single-source]): a
// `ScriptedApp` replays each case's `NV02` frames into a presented `NvGtkHost`; the probe reads
// widget geometry, `gtk_widget_pick`, the click-gesture path, GDK key handling, the widget's
// accessible semantics and a GSK render of the whole surface.
#include "conformance_probe.hpp"

#include <nv/host/testing/host_conformance.generated.hpp>

#include <memory>

void nv_test_gtk_conformance() {
  namespace conf = nv::host::conformance;
  const conf::Report report = nv::host::conformance::run("gtk", [](const conf::Case& c) {
    return std::make_unique<nv::gtk::test::GtkConformanceProbe<conf::Suite>>(c);
  });
  NV_CHECK(report.print("gtk"));
}
