// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
// which toolkit it renders with (`NV_HOST_TOOLKIT_*`) and which node tables it realizes (the
// `table_key()` of every registered plugin). Controls with an OS-native leaf choose it only when
// the host declares that leaf's table; the runtime replays the latest report to every app it
// attaches, so hosts send it after registering plugins and again whenever the set changes.
#pragma once

#include <nv/generated/nv_abi.generated.h>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <span>
#include <vector>

namespace nv::host {

/// Appends the little-endian `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload for `toolkit` and
/// `table_keys` to a cleared `out` (keys past `NV_HOST_ENVIRONMENT_MAX_TABLES` are dropped).
inline void encode_host_environment(uint32_t toolkit, std::span<const uint64_t> table_keys,
                                    std::vector<uint8_t> &out) {
  const size_t count = std::min<size_t>(table_keys.size(), NV_HOST_ENVIRONMENT_MAX_TABLES);
  out.assign(NV_HOST_ENVIRONMENT_HEADER_BYTES + count * 8u, 0u);
  auto put = [&out](size_t at, uint64_t value, size_t bytes) {
    for (size_t i = 0; i < bytes; ++i) out[at + i] = static_cast<uint8_t>(value >> (8u * i));
  };
  put(0u, toolkit, 4u);
  put(4u, count, 4u);
  for (size_t i = 0; i < count; ++i) put(NV_HOST_ENVIRONMENT_HEADER_BYTES + i * 8u, table_keys[i], 8u);
}

/// Pushes the host environment through any session exposing
/// `push_host_event(uint32_t service, uint32_t event, std::span<const uint8_t>)`.
template <class Session>
auto push_host_environment(const Session &session, uint32_t toolkit, std::span<const uint64_t> table_keys) {
  std::vector<uint8_t> payload;
  encode_host_environment(toolkit, table_keys, payload);
  return session.push_host_event(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT,
                                 std::span<const uint8_t>(payload));
}

}  // namespace nv::host
