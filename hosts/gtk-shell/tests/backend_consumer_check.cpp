// Minimal consumer compile/link check: resolves real compiled `.o` symbols from `nv::backend_gtk`
// with zero `nv::{image,svg,canvas}_cxx`.
#include <nv/gtk/host.hpp>
#include <nv/gtk/window_manager.hpp>

int main() {
  auto (nv::gtk::NvGtkHost::*volatile host_pump)() = &nv::gtk::NvGtkHost::pump;
  auto (nv::gtk::NvGtkHost::*volatile host_attach)(NvGetInterfaceFn) = &nv::gtk::NvGtkHost::attach_interface;
  auto (nv::gtk::NvGtkHost::*volatile host_hibernate)() = &nv::gtk::NvGtkHost::hibernate;
  auto volatile mgr_open = &nv::gtk::NvGtkWindowManager::open_window;
  return (host_pump != nullptr && host_attach != nullptr && host_hibernate != nullptr && mgr_open != nullptr) ? 0 : 1;
}
