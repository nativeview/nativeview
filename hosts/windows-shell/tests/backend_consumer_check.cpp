// Minimal consumer compile/link check: includes all public `packages/backends/windows` headers
// and links ONLY `nv::backend_windows` (zero `nv::svg_cxx` or `nv::canvas_cxx`).
#include "NvWinComponent.hpp"
#include "NvWinHost.hpp"
#include "NvWinVisualTree.hpp"
#include "NvWinWindowManager.hpp"
#if defined(_WIN32)
#include "NvWinHostWindow.hpp"
#endif

int main() {
  nv::win::NvWinVisualTree tree;
  return tree.size() == 0u ? 0 : 1;
}
