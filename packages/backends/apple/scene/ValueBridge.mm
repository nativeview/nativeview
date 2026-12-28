#import <nv/apple/value_bridge.h>

#import <CoreFoundation/CoreFoundation.h>

#include <nv/host/bin_codec.hpp>
#include <nv/host/owned_events.hpp>

#include <algorithm>
#include <cmath>
#include <cstring>

namespace nv::apple {

namespace {
constexpr uint32_t kMaxDepth = 32u;

NvValue null_value() noexcept {
  NvValue v{};
  v.tag = NV_VAL_NULL;
  return v;
}

std::string_view sv(NvStrSlice s) noexcept {
  return s.ptr != nullptr ? std::string_view(reinterpret_cast<const char *>(s.ptr), s.len) : std::string_view();
}

id objc_object_from_bin_reader(nv::host::BinReader &r, uint32_t depth = 0u) {
  using nv::host::BinTag;
  if (depth > kMaxDepth) {
    r.skip_value();
    return [NSNull null];
  }
  const BinTag tag = r.peek_tag();
  if (!r.ok()) return [NSNull null];
  switch (tag) {
    case BinTag::Null:
      (void)r.read_null();
      return [NSNull null];
    case BinTag::Bool:
      return @(r.read_bool());
    case BinTag::I64:
      return @(r.read_i64());
    case BinTag::F64: {
      const double d = r.read_f64();
      return std::isfinite(d) ? (id)@(d) : (id)[NSNull null];
    }
    case BinTag::Str:
      return nsstring_from_utf8_or_empty(r.read_str());
    case BinTag::Bytes: {
      const std::span<const uint8_t> b = r.read_bytes();
      return !b.empty() ? [NSData dataWithBytes:b.data() length:b.size()] : [NSData data];
    }
    case BinTag::Array: {
      const auto mark = r.begin_array();
      NSMutableArray *a = [NSMutableArray arrayWithCapacity:mark.count];
      for (uint32_t i = 0u; i < mark.count && r.ok(); ++i) {
        [a addObject:objc_object_from_bin_reader(r, depth + 1u)];
      }
      r.end(mark);
      return a;
    }
    case BinTag::Map: {
      const auto mark = r.begin_map();
      NSMutableDictionary *m = [NSMutableDictionary dictionaryWithCapacity:mark.count];
      for (uint32_t i = 0u; i < mark.count && r.ok(); ++i) {
        const std::string_view key = r.read_map_key();
        if (!r.ok()) break;
        m[nsstring_from_utf8_or_empty(key)] = objc_object_from_bin_reader(r, depth + 1u);
      }
      r.end(mark);
      return m;
    }
  }
  return [NSNull null];
}
}  // namespace

NvStrSlice ValueArena::str(std::string_view s) {
  const std::string &owned = strings_.emplace_back(s);
  return NvStrSlice{reinterpret_cast<const uint8_t *>(owned.data()), owned.size()};
}

NvBufferSlice ValueArena::bytes(const void *data, size_t len) {
  if (data == nullptr || len == 0u) return NvBufferSlice{nullptr, 0u};
  const std::string &owned = strings_.emplace_back(static_cast<const char *>(data), len);
  return NvBufferSlice{reinterpret_cast<const uint8_t *>(owned.data()), owned.size()};
}

NvValue nv_value_from_objc_object(id obj, ValueArena &arena, uint32_t depth) {
  NvValue v = null_value();
  if (obj == nil || obj == [NSNull null] || depth > kMaxDepth) return v;
  if ([obj isKindOfClass:[NSString class]]) {
    v.tag = NV_VAL_STR;
    v.data.str_val = arena.str(((NSString *)obj).UTF8String ?: "");
  } else if ([obj isKindOfClass:[NSNumber class]]) {
    NSNumber *n = obj;
    if (CFGetTypeID((__bridge CFTypeRef)n) == CFBooleanGetTypeID()) {
      v.tag = NV_VAL_BOOL;
      v.data.bool_val = n.boolValue ? 1u : 0u;
    } else if (CFNumberIsFloatType((__bridge CFNumberRef)n)) {
      v.tag = NV_VAL_F64;
      v.data.f64_val = n.doubleValue;
    } else {
      v.tag = NV_VAL_I64;
      v.data.i64_val = n.longLongValue;
    }
  } else if ([obj isKindOfClass:[NSData class]]) {
    NSData *d = obj;
    v.tag = NV_VAL_BYTES;
    v.data.bytes_val = arena.bytes(d.bytes, d.length);
  } else if ([obj isKindOfClass:[NSArray class]]) {
    NSArray *a = obj;
    NvValue *items = arena.values(a.count);
    for (NSUInteger i = 0; i < a.count; ++i) items[i] = nv_value_from_objc_object(a[i], arena, depth + 1u);
    v.tag = NV_VAL_ARRAY;
    v.data.array_val = NvValueArray{items, a.count};
  } else if ([obj isKindOfClass:[NSDictionary class]]) {
    const std::vector<NvMapEntry> entries = map_entries_from_dictionary(obj, arena, depth);
    NvMapEntry *stored = arena.entries(entries.size());
    std::copy(entries.begin(), entries.end(), stored);
    v.tag = NV_VAL_MAP;
    v.data.map_val = NvValueMap{stored, entries.size()};
  }
  return v;
}

std::vector<NvMapEntry> map_entries_from_dictionary(NSDictionary<NSString *, id> *props, ValueArena &arena, uint32_t depth) {
  std::vector<NvMapEntry> out;
  if (depth > kMaxDepth) return out;
  // Filter before sorting: `compare:` on a mixed-key dictionary (NSNumber vs NSString) throws.
  NSMutableArray<NSString *> *keys = [NSMutableArray arrayWithCapacity:props.count];
  for (id key in props) {
    if ([key isKindOfClass:[NSString class]]) [keys addObject:key];
  }
  [keys sortUsingSelector:@selector(compare:)];
  out.reserve(keys.count);
  for (NSString *key in keys) {
    NvMapEntry e{};
    e.key = arena.str(key.UTF8String ?: "");
    e.value = nv_value_from_objc_object(props[key], arena, depth + 1u);
    out.push_back(e);
  }
  return out;
}

id objc_object_from_nv_value(const NvValue &v, uint32_t depth) {
  if (depth > kMaxDepth) return [NSNull null];
  switch (v.tag) {
    case NV_VAL_BOOL: return @(v.data.bool_val != 0u);
    case NV_VAL_I64: return @(v.data.i64_val);
    case NV_VAL_F64: return std::isfinite(v.data.f64_val) ? (id)@(v.data.f64_val) : (id)[NSNull null];
    case NV_VAL_STR: return nsstring_from_utf8_or_empty(sv(v.data.str_val));
    case NV_VAL_BYTES:
      return v.data.bytes_val.ptr != nullptr ? [NSData dataWithBytes:v.data.bytes_val.ptr length:v.data.bytes_val.len]
                                             : [NSData data];
    case NV_VAL_ARRAY: {
      NSMutableArray *a = [NSMutableArray arrayWithCapacity:v.data.array_val.len];
      for (size_t i = 0; i < v.data.array_val.len && v.data.array_val.ptr != nullptr; ++i) {
        [a addObject:objc_object_from_nv_value(v.data.array_val.ptr[i], depth + 1u)];
      }
      return a;
    }
    case NV_VAL_MAP: {
      NSMutableDictionary *m = [NSMutableDictionary dictionaryWithCapacity:v.data.map_val.len];
      for (size_t i = 0; i < v.data.map_val.len && v.data.map_val.ptr != nullptr; ++i) {
        const NvMapEntry &e = v.data.map_val.ptr[i];
        m[nsstring_from_utf8_or_empty(sv(e.key))] = objc_object_from_nv_value(e.value, depth + 1u);
      }
      return m;
    }
    default: return [NSNull null];
  }
}

NSString *event_name(const NvEvent &ev, NvEventBatch batch) {
  if (nv::host::is_custom_event(ev)) {
    const std::string_view custom = nv::host::event_custom_name(ev, batch);
    return !custom.empty() ? nsstring_from_utf8_or_empty(custom) : @"custom";
  }
  if (ev.table == NV_TABLE_INTERACTION) {
    switch (ev.event) {
      case NV_INTERACTION_EVENT_PRESS: return @"press";
      case NV_INTERACTION_EVENT_CONTEXT_MENU: return @"contextMenu";
      case NV_INTERACTION_EVENT_FOCUS: return @"focus";
      case NV_INTERACTION_EVENT_BLUR: return @"blur";
      case NV_INTERACTION_EVENT_KEY_DOWN: return @"keyDown";
      case NV_INTERACTION_EVENT_KEY_UP: return @"keyUp";
      case NV_INTERACTION_EVENT_POINTER_DOWN: return @"pointerDown";
      case NV_INTERACTION_EVENT_POINTER_MOVE: return @"pointerMove";
      case NV_INTERACTION_EVENT_POINTER_UP: return @"pointerUp";
      case NV_INTERACTION_EVENT_POINTER_ENTER: return @"pointerEnter";
      case NV_INTERACTION_EVENT_POINTER_LEAVE: return @"pointerLeave";
      case NV_INTERACTION_EVENT_WHEEL: return @"wheel";
      case NV_INTERACTION_EVENT_PASTE: return @"paste";
      default: break;
    }
  } else if (ev.table == NV_TABLE_SCROLL) {
    if (ev.event == NV_SCROLL_EVENT_SCROLL) return @"scroll";
    if (ev.event == NV_SCROLL_EVENT_SNAP) return @"scrollSnap";
    if (ev.event == NV_SCROLL_EVENT_PREPARE) return @"scrollPrepare";
  } else if (ev.table == NV_TABLE_LAYOUT) {
    if (ev.event == NV_LAYOUT_EVENT_LAYOUT) return @"layout";
    if (ev.event == NV_LAYOUT_EVENT_RESIZE) return @"resize";
    if (ev.event == NV_LAYOUT_EVENT_VISIBILITY) return @"visibility";
  } else {
    return @"tableEvent";
  }
  return @"custom";
}

NSDictionary<NSString *, id> *payload_dictionary_from_event(const NvEvent &ev, NvEventBatch batch) {
  NSMutableDictionary *p = [NSMutableDictionary dictionary];
  p[@"nodeId"] = @(ev.node);
  p[@"surfaceId"] = @(ev.surface);
  p[@"timestampUs"] = @(ev.timestamp);
  if (nv::host::is_custom_event(ev)) {
    const std::span<const uint8_t> data = nv::host::event_custom_data(ev, batch);
    if (!data.empty()) {
      if (nv::host::BinReader::validate(data) == nv::host::BinError::None) {
        nv::host::BinReader reader(data);
        if (reader.peek_tag() != nv::host::BinTag::Null) {
          p[@"value"] = objc_object_from_bin_reader(reader);
        }
      } else {
        p[@"value"] = [NSData dataWithBytes:data.data() length:data.size()];
      }
    }
    return p;
  }
  if (ev.table == NV_TABLE_INTERACTION) {
    switch (ev.event) {
      case NV_INTERACTION_EVENT_PRESS:
      case NV_INTERACTION_EVENT_CONTEXT_MENU:
        p[@"x"] = @(nv::host::event_payload_f32(ev, 0u));
        p[@"y"] = @(nv::host::event_payload_f32(ev, 1u));
        break;
      case NV_INTERACTION_EVENT_POINTER_DOWN:
      case NV_INTERACTION_EVENT_POINTER_MOVE:
      case NV_INTERACTION_EVENT_POINTER_UP:
      case NV_INTERACTION_EVENT_POINTER_ENTER:
      case NV_INTERACTION_EVENT_POINTER_LEAVE:
        p[@"x"] = @(nv::host::event_payload_f32(ev, 0u));
        p[@"y"] = @(nv::host::event_payload_f32(ev, 1u));
        p[@"pointerId"] = @(ev.payload[2]);
        break;
      case NV_INTERACTION_EVENT_WHEEL:
        p[@"deltaX"] = @(nv::host::event_payload_f32(ev, 0u));
        p[@"deltaY"] = @(nv::host::event_payload_f32(ev, 1u));
        break;
      case NV_INTERACTION_EVENT_KEY_DOWN:
      case NV_INTERACTION_EVENT_KEY_UP: {
        p[@"keyCode"] = @(ev.payload[0]);
        const std::string_view key = nv::host::event_key(ev, batch);
        if (!key.empty()) p[@"key"] = nsstring_from_utf8_or_empty(key);
        const std::string_view code = nv::host::event_code(ev, batch);
        if (!code.empty()) p[@"code"] = nsstring_from_utf8_or_empty(code);
        break;
      }
      default:
        break;
    }
  } else if (ev.table == NV_TABLE_SCROLL || ev.table == NV_TABLE_LAYOUT) {
    p[@"x"] = @(nv::host::event_payload_f32(ev, 0u));
    p[@"y"] = @(nv::host::event_payload_f32(ev, 1u));
    p[@"width"] = @(nv::host::event_payload_f32(ev, 2u));
    p[@"height"] = @(nv::host::event_payload_f32(ev, 3u));
  } else if ((ev.flags & NV_EVENT_FLAG_UTF8_BYTES) != 0u) {
    p[@"table"] = @(ev.table);
    p[@"event"] = @(ev.event);
    p[@"text"] = nsstring_from_utf8_or_empty(nv::host::event_text(ev, batch));
  }
  return p;
}

NSData *payload_bytes_from_event(const NvEvent &ev, NvEventBatch batch) {
  const std::span<const uint8_t> data =
      nv::host::is_custom_event(ev) ? nv::host::event_custom_data(ev, batch) : nv::host::event_bytes(ev, batch);
  return !data.empty() ? [NSData dataWithBytes:data.data() length:data.size()] : [NSData data];
}

}  // namespace nv::apple