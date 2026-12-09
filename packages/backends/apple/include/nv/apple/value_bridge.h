#pragma once

#import <Foundation/Foundation.h>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/platform/apple_objc.hpp>

#include <cstdint>
#include <deque>
#include <string>
#include <string_view>
#include <vector>

namespace nv::apple {

/// Owns the backing storage of `NvValue` graphs built from Foundation objects (strings, bytes,
/// arrays, map entries) until `reset()`; pointers stay stable while it lives.
class ValueArena {
 public:
  void reset() noexcept {
    strings_.clear();
    values_.clear();
    entries_.clear();
  }
  NvStrSlice str(std::string_view s);
  NvBufferSlice bytes(const void *_Nullable data, size_t len);
  NvValue *_Nonnull values(size_t n) { return values_.emplace_back(n).data(); }
  NvMapEntry *_Nonnull entries(size_t n) { return entries_.emplace_back(n).data(); }

 private:
  std::deque<std::string> strings_;
  std::deque<std::vector<NvValue>> values_;
  std::deque<std::vector<NvMapEntry>> entries_;
};

using host::apple::nsstring_from_utf8_or_empty;
using host::apple::nsstring_or_nil_from_utf8;

/// Recursively converts `NSDictionary` / `NSArray` / `NSString` / `NSNumber` / `NSData` / `NSNull`
/// into an arena-backed `NvValue`. `depth` counts container nesting (one per array / dictionary
/// level); a value deeper than the limit, or an unknown object, becomes null.
NvValue nv_value_from_objc_object(id _Nullable obj, ValueArena &arena, uint32_t depth = 0u);

/// Recursively converts a borrowed `NvValue` into Foundation objects (`NSNull` for null).
id _Nonnull objc_object_from_nv_value(const NvValue &value, uint32_t depth = 0u);

/// Builds `NvMapEntry` props from a dictionary at nesting `depth`: only `NSString` keys (others
/// are skipped, never compared), sorted for deterministic order; empty beyond the depth limit.
std::vector<NvMapEntry> map_entries_from_dictionary(NSDictionary<NSString *, id> *_Nonnull props, ValueArena &arena,
                                                     uint32_t depth = 0u);

/// Event name (`"press"`, `"tableEvent"`, custom name, …), payload dictionary, and raw binary
/// payload bytes (`event_custom_data` for custom events, else the raw event bytes) of an outbound
/// app event inside `batch`.
NSString *_Nonnull event_name(const NvEvent &ev, NvEventBatch batch);
NSDictionary<NSString *, id> *_Nonnull payload_dictionary_from_event(const NvEvent &ev, NvEventBatch batch);
NSData *_Nonnull payload_bytes_from_event(const NvEvent &ev, NvEventBatch batch);

}  // namespace nv::apple