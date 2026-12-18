// NV host runtime: appending little-endian words to a byte buffer (resource payloads, draw lists,
// uniform blocks), on top of the alignment-free `nv_store_*_le` stores of `api.h`.
#pragma once

#include "api.h"

#include <cstddef>
#include <cstdint>
#include <vector>

namespace nv::host {

/// Appends `v` to `out` as 4 little-endian bytes.
inline void append_u32_le(std::vector<uint8_t>& out, uint32_t v) {
  const size_t at = out.size();
  out.resize(at + 4u);
  nv_store_u32_le(out.data() + at, v);
}

}  // namespace nv::host
