#pragma once

#include <windows.h>
#include <winrt/base.h>

namespace nv::host {

/// Makes WinRT usable on this thread. A thread that already belongs to a single-threaded apartment
/// keeps it.
inline void ensure_winrt_apartment() {
  try {
    winrt::init_apartment(winrt::apartment_type::multi_threaded);
  } catch (const winrt::hresult_error& e) {
    if (e.code() != RPC_E_CHANGED_MODE) throw;
  }
}

}  // namespace nv::host
