// Minimal consumer compile-check: links ONLY `nve::backend_qt` (zero `nve::{svg,canvas}_cxx`).
#include "NveQtHost.hpp"
#include "NveQtWidget.hpp"
#include "NveQtWindowManager.hpp"

int main() {
  static_assert(sizeof(nve::qt::QtHostConfig) > 0u);
  static_assert(sizeof(nve::qt::QtPaintContext) > 0u);
  return 0;
}
