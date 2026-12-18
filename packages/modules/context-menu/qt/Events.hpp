// `nv.context_menu` table event dispatch shared by the Qt Widgets (`Widget.cpp`) and Qt Quick
// (`Quick.cpp`) leaves.
#pragma once

#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/qt/host.hpp>

#include <array>
#include <cstdint>

namespace nv::context_menu_qt {

/// Dispatches `event_id` for `e`'s node (`w0` in the first payload word) while it is mounted.
template <class Entry>
void dispatch_menu_event(Entry& e, uint32_t event_id, uint32_t w0 = 0u) {
  if (e.host == nullptr) return;
  const std::array<uint32_t, 6> words{w0, 0u, 0u, 0u, 0u, 0u};
  (void)e.host->dispatch_table_event(NV_TABLE_CONTEXT_MENU_KEY, e.id, event_id, words);
}

}  // namespace nv::context_menu_qt
