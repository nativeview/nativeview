// Minimal consumer compile/link check: resolves real compiled `.o` symbols from `nve::backend_gtk`
// with zero `nve::{svg,canvas}_cxx`.
#include "NveGtkHost.hpp"
#include "NveGtkWindowManager.hpp"

int main() {
  auto (nve::gtk::NveGtkHost::*volatile host_pump)() = &nve::gtk::NveGtkHost::pump;
  auto (nve::gtk::NveGtkHost::*volatile host_attach)(NveGetInterfaceFn) = &nve::gtk::NveGtkHost::attach_interface;
  auto volatile mgr_open = &nve::gtk::NveGtkWindowManager::open_window;
  auto (nve::gtk::GtkTextureLruCache::*volatile cache_clear)() = &nve::gtk::GtkTextureLruCache::clear;
  return (host_pump != nullptr && host_attach != nullptr && mgr_open != nullptr && cache_clear != nullptr) ? 0 : 1;
}
