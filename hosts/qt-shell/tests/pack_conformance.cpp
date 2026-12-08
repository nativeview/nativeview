// Opt-in Qt 6 Widgets runner for the single-sourced pack-level module conformance suite
// (`nv.canvas`, `nv.svg`, `nv.shader`, `nv.gauge`, `nv.chart`), strictly outside zero-module backend conformance.
#include "conformance_probe.hpp"
#include "nv_host_modules.generated.h"

#include <nv/host/testing/pack_conformance.generated.hpp>

#include <iostream>
#include <memory>

int main(int argc, char** argv) {
  QApplication qapp(argc, argv);
  namespace pack = nv::host::pack_conformance;
  const pack::Report report = pack::run("qt", [](const pack::Case& c) {
    return std::make_unique<nv::qt::test::QtConformanceProbe<pack::Suite>>(
        c, [](nv::qt::QtHost& host) { nv::host_modules::register_component_plugins(host); });
  });
  if (!report.print("qt (pack)")) return 1;
  std::cout << "nv_qt_pack_conformance_test: ok\n";
  return 0;
}
