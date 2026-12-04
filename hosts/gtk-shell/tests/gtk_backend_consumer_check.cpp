// Minimal consumer compile/link check: resolves real compiled `.o` symbols from `nve::backend_gtk`
// with zero `nve::{image,svg,canvas}_cxx`.
#include "NveGtkHost.hpp"
#include "NveGtkWindowManager.hpp"

int main() {
  auto (nve::gtk::NveGtkHost::*volatile host_pump)() = &nve::gtk::NveGtkHost::pump;
  auto (nve::gtk::NveGtkHost::*volatile host_attach)(NveGetInterfaceFn) = &nve::gtk::NveGtkHost::attach_interface;
  auto (nve::gtk::NveGtkHost::*volatile host_hibernate)() = &nve::gtk::NveGtkHost::hibernate;
  auto volatile mgr_open = &nve::gtk::NveGtkWindowManager::open_window;
  return (host_pump != nullptr && host_attach != nullptr && host_hibernate != nullptr && mgr_open != nullptr) ? 0 : 1;
}
