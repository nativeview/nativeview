// Opt-in GTK4 runner for the single-sourced pack-level module conformance suite
// (`nv.canvas`, `nv.svg`, `nv.shader`, `nv.gauge`, `nv.chart`), strictly outside zero-module backend conformance.
#include "conformance_probe.hpp"
#include "nv_host_modules.generated.h"

#include <nv/host/testing/pack_conformance.generated.hpp>

#include <iostream>
#include <memory>

int main() {
  gtk_init();
  namespace pack = nv::host::pack_conformance;
  const pack::Report report = pack::run("gtk", [](const pack::Case& c) {
    return std::make_unique<nv::gtk::test::GtkConformanceProbe<pack::Suite>>(
        c, [](nv::gtk::NvGtkHost& host) { nv::host_modules::register_component_plugins(host); });
  });
  if (!report.print("gtk (pack)")) return 1;
  std::cout << "nv_gtk_pack_conformance_test: ok\n";
  return 0;
}
