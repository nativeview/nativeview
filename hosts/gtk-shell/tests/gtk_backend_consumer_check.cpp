// Minimal consumer compile-check: links ONLY `nve::backend_gtk` (zero `nve::{svg,canvas}_cxx`).
#include "NveGtkHost.hpp"
#include "NveGtkWindowManager.hpp"

int main() {
  static_assert(sizeof(nve::gtk::GtkHostConfig) > 0u);
  static_assert(sizeof(nve::gtk::GtkPaintContext) > 0u);
  static_assert(sizeof(nve::gtk::GtkFlyoutHooks) > 0u);
  return 0;
}
