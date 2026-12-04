// Minimal consumer compile/link check: includes all public `packages/backends/windows` headers
// and links ONLY `nve::backend_windows` (zero `nve::svg_cxx` or `nve::canvas_cxx`).
#include "NveWinComponent.hpp"
#include "NveWinHost.hpp"
#include "NveWinVisualTree.hpp"
#include "NveWinWindowManager.hpp"
#if defined(_WIN32)
#include "NveWinHostWindow.hpp"
#endif

int main() {
  nve::win::NveWinVisualTree tree;
  return tree.size() == 0u ? 0 : 1;
}
