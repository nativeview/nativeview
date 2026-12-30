#import "State.h"
#import <nv/apple/component_host.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/clock.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>

#include <algorithm>
#include <array>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::text_input::apple {

namespace {

struct TextEventSpec {
  NvTextInputEvent kind;
  std::string text;
  bool has_text = true;
  std::array<uint32_t, 6> words{};
};

std::string view_shown_utf8(NvPlatformView *view) {
  if (view == nil) return {};
#if TARGET_OS_OSX
  if ([view isKindOfClass:[NSTextField class]]) {
    NSString *s = ((NSTextField *)view).stringValue ?: @"";
    return s.UTF8String ?: "";
  }
  if ([view isKindOfClass:[NSTextView class]]) {
    NSString *s = ((NSTextView *)view).string ?: @"";
    return s.UTF8String ?: "";
  }
#else
  if ([view isKindOfClass:[UITextField class]]) {
    NSString *s = ((UITextField *)view).text ?: @"";
    return s.UTF8String ?: "";
  }
  if ([view isKindOfClass:[UITextView class]]) {
    NSString *s = ((UITextView *)view).text ?: @"";
    return s.UTF8String ?: "";
  }
#endif
  return {};
}

std::string committed_segment(std::string_view before, std::string_view after) {
  if (before == after) return {};
  size_t prefix = 0u;
  const size_t min_len = std::min(before.size(), after.size());
  while (prefix < min_len && before[prefix] == after[prefix]) ++prefix;
  while (prefix > 0u && prefix < after.size() && (static_cast<uint8_t>(after[prefix]) & 0xC0u) == 0x80u) --prefix;
  size_t suffix = 0u;
  while (suffix < (before.size() - prefix) && suffix < (after.size() - prefix) &&
         before[before.size() - 1u - suffix] == after[after.size() - 1u - suffix]) {
    ++suffix;
  }
  while (suffix > 0u && (static_cast<uint8_t>(after[after.size() - suffix]) & 0xC0u) == 0x80u) --suffix;
  const size_t end = after.size() - suffix;
  return end > prefix ? std::string(after.substr(prefix, end - prefix)) : std::string{};
}

NSString *clamp_max_length(NSString *text, uint32_t max_len, bool &clamped) {
  clamped = false;
  NSString *safe = text ?: @"";
  if (max_len == 0u || safe.length <= max_len) return safe;
  __block uint32_t count = 0u;
  __block NSUInteger end = safe.length;
  __block bool did_clamp = false;
  [safe enumerateSubstringsInRange:NSMakeRange(0u, safe.length)
                           options:NSStringEnumerationByComposedCharacterSequences | NSStringEnumerationSubstringNotRequired
                        usingBlock:^(__unused NSString *sub, NSRange r, __unused NSRange enc, BOOL *stop) {
                          if (count == max_len) {
                            end = r.location;
                            did_clamp = true;
                            *stop = YES;
                            return;
                          }
                          ++count;
                        }];
  clamped = did_clamp;
  return did_clamp ? [safe substringToIndex:end] : safe;
}

void dispatch_text_events(NvAppleComponentHost *host, uint32_t node_id, const std::vector<TextEventSpec> &specs) {
  if (host == nil || node_id == 0u || specs.empty()) return;
  nv::host::OwnedEvents evs;
  const uint32_t surface_id = host.surfaceId;
  const uint64_t ts = nv::host::steady_now_us();
  for (const auto &spec : specs) {
    if (spec.has_text) {
      (void)evs.push_table_event_text(
          NV_TABLE_TEXT_INPUT_KEY, surface_id, node_id, ts, static_cast<uint32_t>(spec.kind),
          spec.text, 0u, spec.words);
    } else {
      (void)evs.push_table_event(
          NV_TABLE_TEXT_INPUT_KEY, surface_id, node_id, ts, static_cast<uint32_t>(spec.kind),
          0u, spec.words);
    }
  }
  if (!evs.empty()) [host dispatchOwnedEvents:std::move(evs)];
}

void dispatch_single_text_event(NvAppleComponentHost *host, uint32_t node_id, NvTextInputEvent kind,
                                std::string_view text) {
  if (host == nil || node_id == 0u) return;
  nv::host::OwnedEvents evs;
  if (evs.push_table_event_text(
          NV_TABLE_TEXT_INPUT_KEY, host.surfaceId, node_id, nv::host::steady_now_us(),
          static_cast<uint32_t>(kind), text)) {
    [host dispatchOwnedEvents:std::move(evs)];
  }
}

void dispatch_focus_events(NvAppleComponentHost *host, uint32_t node_id, bool close_composition, bool focused) {
  if (host == nil || node_id == 0u) return;
  nv::host::OwnedEvents evs;
  const uint32_t surface_id = host.surfaceId;
  const uint64_t ts = nv::host::steady_now_us();
  if (close_composition) {
    (void)evs.push_table_event_text(
        NV_TABLE_TEXT_INPUT_KEY, surface_id, node_id, ts,
        static_cast<uint32_t>(NV_TEXT_INPUT_EVENT_COMPOSITION_END), "");
  }
  if (focused) (void)evs.push_focus(surface_id, node_id, ts);
  else (void)evs.push_blur(surface_id, node_id, ts);
  if (!evs.empty()) [host dispatchOwnedEvents:std::move(evs)];
}

struct LiveAppValue {
  std::string value;
  uint32_t value_gen = 0u;
  uint32_t selection_start = 0u;
  uint32_t selection_end = 0u;
  uint32_t selection_gen = 0u;
};

std::optional<LiveAppValue> read_live_app_value(NvAppleComponentHost *host, uint32_t node_id) {
  if (host == nil || node_id == 0u) return std::nullopt;
  __block std::optional<LiveAppValue> out;
  [host withSceneReader:^(const nv::host::SceneReader &scene) {
    const uint32_t idx = nv::host::node_index(node_id);
    const NvNodeRow *row = scene.is_live(idx) ? scene.row(idx) : nullptr;
    if (row == nullptr || row->generation != nv::host::node_generation(node_id)) return;
    nv::host::BoundTable table;
    table.bind(scene, NV_TABLE_TEXT_INPUT_DESC);
    if (!table.has(idx)) return;
    const auto r = table.at(idx);
    out = LiveAppValue{
        std::string(r.str(NV_TABLE_TEXT_INPUT_VALUE, scene)),
        r.bits(NV_TABLE_TEXT_INPUT_VALUE_GEN),
        r.bits(NV_TABLE_TEXT_INPUT_SELECTION_START),
        r.bits(NV_TABLE_TEXT_INPUT_SELECTION_END),
        r.bits(NV_TABLE_TEXT_INPUT_SELECTION_GEN),
    };
  }];
  return out;
}

/// Records a user edit about to be emitted as `Change`: it supersedes any deferred app value and
/// controlled selection (the pending `selection_gen` counts as consumed) and returns the
/// selection payload words clamped to `text`.
std::array<uint32_t, 6> commit_user_change(AppleTextInputNodeState &st, const std::string &text,
                                           std::optional<TextSelection> selection) {
  st.last_committed = text;
  st.pending_app.reset();
  st.pending_value_gen.reset();
  if (st.pending_selection_gen.has_value()) st.last_selection_gen = *st.pending_selection_gen;
  st.pending_selection_gen.reset();
  st.pending_selection.reset();
  if (!selection.has_value()) return {};
  const TextSelection clamped = clamp_text_selection(text, *selection);
  st.last_selection = clamped.ordered();
  return encode_selection_payload(clamped);
}

}  // namespace

bool TextInputPluginState::should_apply_app_text(NvAppleComponentHost *host, uint32_t node_id, NSString *value,
                                                 uint32_t value_gen, NSString *shown, BOOL has_marked,
                                                 std::optional<nv::text_input::TextSelection> live_selection) {
  auto &st = nodes[node_id];
  const std::string val_str = value.UTF8String ?: "";
  if (has_marked) {
    st.pending_app = val_str;
    st.pending_value_gen = value_gen;
    return false;
  }
  if (st.composing) {
    const std::string shown_str = shown.UTF8String ?: "";
    const std::string committed = committed_segment(st.pre_comp, shown_str);
    st.composing = false;
    st.comp_text.clear();
    st.pre_comp.clear();
    std::vector<TextEventSpec> batch;
    batch.push_back({NV_TEXT_INPUT_EVENT_COMPOSITION_END, committed, true, {}});
    const bool emitted = st.controlled.user_edited(shown_str);
    if (emitted) {
      if (host != nil && host.isReconciling) st.synced = false;
      batch.push_back({NV_TEXT_INPUT_EVENT_CHANGE, shown_str, true, commit_user_change(st, shown_str, live_selection)});
    }
    dispatch_text_events(host, node_id, batch);
    auto it = nodes.find(node_id);
    if (it == nodes.end()) return false;
    if (emitted) {
      it->second.pending_app = val_str;
      it->second.pending_value_gen = value_gen;
      return false;
    }
  }
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return false;
  auto &live = it->second;
  live.pending_app.reset();
  live.pending_value_gen.reset();
  if (live.synced && value_gen == live.controlled.last_value_gen() && val_str == live.controlled.app_value()) {
    return false;
  }
  const bool write = live.controlled.app_published_with_gen(val_str, value_gen, shown.UTF8String ?: "");
  live.synced = true;
  if (write) live.last_committed = val_str;
  return write;
}

void TextInputPluginState::sync_selection(uint32_t node_id, NvPlatformView *view, uint32_t sel_start,
                                          uint32_t sel_end, uint32_t sel_gen, BOOL has_marked) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  auto &st = it->second;
  if (sel_gen == 0u) {
    st.last_selection_gen = 0u;
    st.pending_selection.reset();
    st.pending_selection_gen.reset();
    return;
  }
  if (sel_gen == st.last_selection_gen) {
    if (st.pending_selection_gen.has_value()) {
      st.pending_selection.reset();
      st.pending_selection_gen.reset();
    }
    return;
  }
  const TextSelection requested{sel_start, sel_end};
  // While IME composes or a synchronous edit verdict is pending, the shown text is not final:
  // keep the unclamped request so it clamps against the text the field ends up showing.
  if (has_marked || st.composing || st.awaiting_verdict) {
    st.pending_selection = requested;
    st.pending_selection_gen = sel_gen;
    return;
  }
  st.last_selection_gen = sel_gen;
  st.pending_selection_gen.reset();
  const std::string shown_utf8 = view_shown_utf8(view);
  const TextSelection clamped = clamp_text_selection(shown_utf8, requested);
  st.last_selection = clamped.ordered();
  const auto scope = st.controlled.host_write();
  if (write_text_input_selection(view, shown_utf8, clamped)) {
    st.pending_selection.reset();
  } else {
    st.pending_selection = clamped;
  }
}

void TextInputPluginState::apply_pending_selection_if_needed(uint32_t node_id, NvPlatformView *view, BOOL has_marked) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  auto &st = it->second;
  if (has_marked || st.composing || !st.pending_selection.has_value()) return;
  if (st.pending_selection_gen.has_value()) {
    const TextSelection req = *st.pending_selection;
    const uint32_t gen = *st.pending_selection_gen;
    st.pending_selection.reset();
    st.pending_selection_gen.reset();
    sync_selection(node_id, view, req.anchor, req.focus, gen, NO);
    return;
  }
  const TextSelection target = *st.pending_selection;
  const std::string shown_utf8 = view_shown_utf8(view);
  const TextSelection clamped = clamp_text_selection(shown_utf8, target);
  st.last_selection = clamped.ordered();
  const auto scope = st.controlled.host_write();
  if (write_text_input_selection(view, shown_utf8, clamped)) {
    st.pending_selection.reset();
  }
}

void TextInputPluginState::record_selection_baseline(uint32_t node_id, NvPlatformView *view) {
  auto it = nodes.find(node_id);
  if (it == nodes.end() || is_text_input_composing_ime(view)) return;
  it->second.last_selection = read_text_input_selection(view, view_shown_utf8(view));
}

void TextInputPluginState::handle_editor_attached(uint32_t node_id, NvPlatformView *view) {
  handle_focus(node_id, YES);
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  const BOOL has_marked = is_text_input_composing_ime(view);
  if (it->second.pending_selection.has_value()) {
    apply_pending_selection_if_needed(node_id, view, has_marked);
    return;
  }
  const std::string shown = view_shown_utf8(view);
  handle_selection_change(node_id, shown, read_text_input_selection(view, shown), has_marked);
}

void TextInputPluginState::emit_selection_rect(uint32_t node_id, uint32_t query_start, uint32_t query_end,
                                               uint32_t query_gen) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  auto &st = it->second;
  if (query_gen == 0u) {
    if (!st.listens_selection_rect) return;
  } else if (query_gen != st.current_rect_query_gen || !st.selection_rect.has_pending_query(query_gen)) {
    return;
  }
  NvAppleComponentHost *host = st.host;
  NvPlatformView *view = st.view;
  if (host == nil || view == nil || host.isReconciling) return;
  const bool composing = st.composing || is_text_input_composing_ime(view);
  const auto rect = measure_apple_selection_rect(host, view, query_start, query_end, st.secure, composing, query_gen,
                                                 st.style_rev, query_gen == 0u ? &st.rect_input_cache : nullptr);
  if (!rect || !st.selection_rect.should_emit(*rect)) return;
  nv::host::OwnedEvents evs;
  if (evs.push_table_event(NV_TABLE_TEXT_INPUT_KEY, host.surfaceId, node_id, nv::host::steady_now_us(),
                           static_cast<uint32_t>(NV_TEXT_INPUT_EVENT_SELECTION_RECT), 0u,
                           encode_selection_rect_payload(*rect))) {
    if (query_gen != 0u) st.selection_rect.ack_query(query_gen);
    [host dispatchOwnedEvents:std::move(evs)];
  }
}

void TextInputPluginState::handle_selection_change(uint32_t node_id, std::string_view shown,
                                                   std::optional<nv::text_input::TextSelection> selection,
                                                   BOOL has_marked) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  auto &st = it->second;
  if (st.controlled.writing() || !selection.has_value()) return;
  if (has_marked || st.composing) {
    if (st.listens_selection_rect) {
      emit_selection_rect(node_id, kRectQueryLive, kRectQueryLive, 0u);
    }
    return;
  }
  // AppKit and UIKit can report the post-edit range before the text edit. Change carries
  // that range, so keep the previous selection until the matching text is committed.
  if (shown != st.last_committed) return;
  const TextSelection sel = *selection;
  st.pending_selection.reset();
  const bool sel_changed = !st.last_selection.has_value() || *st.last_selection != sel;
  st.last_selection = sel;
  if (sel_changed && st.listens_selection_change) {
    NvAppleComponentHost *host = st.host;
    nv::host::OwnedEvents evs;
    if (evs.push_table_event(NV_TABLE_TEXT_INPUT_KEY, host.surfaceId, node_id, nv::host::steady_now_us(),
                             static_cast<uint32_t>(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 0u,
                             encode_selection_payload(sel))) {
      [host dispatchOwnedEvents:std::move(evs)];
    }
  }
  if (auto cur = nodes.find(node_id); cur != nodes.end() && cur->second.listens_selection_rect) {
    emit_selection_rect(node_id, kRectQueryLive, kRectQueryLive, 0u);
  }
}

void TextInputPluginState::handle_edit(uint32_t node_id, NSString *text, BOOL has_marked, NSString *marked_text,
                                       std::optional<nv::text_input::TextSelection> selection,
                                       void (^write_back)(NSString *next_text)) {
  auto it0 = nodes.find(node_id);
  if (it0 == nodes.end()) return;
  NvAppleComponentHost *host = it0->second.host;
  auto &st = it0->second;
  if (st.controlled.writing()) return;

  if (has_marked) {
    const std::string preedit = marked_text.UTF8String ?: "";
    if (!st.composing) {
      st.composing = true;
      st.pre_comp = st.last_committed;
      st.comp_text = preedit;
      dispatch_single_text_event(host, node_id, NV_TEXT_INPUT_EVENT_COMPOSITION_START, preedit);
    } else if (preedit != st.comp_text) {
      st.comp_text = preedit;
      dispatch_single_text_event(host, node_id, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit);
    }
    if (auto cur = nodes.find(node_id); cur != nodes.end() && cur->second.listens_selection_rect) {
      emit_selection_rect(node_id, kRectQueryLive, kRectQueryLive, 0u);
    }
    return;
  }

  bool clamped = false;
  NSString *safe_text = clamp_max_length(text, st.max_length, clamped);
  const std::string cur = safe_text.UTF8String ?: "";
  if (clamped && write_back != nil) {
    const auto scope = st.controlled.host_write();
    write_back(safe_text);
    st.spans_cache.invalidate();
    if (NvPlatformView *view = st.view) selection = read_text_input_selection(view, cur);
  }

  std::vector<TextEventSpec> batch;
  const bool was_composing = st.composing;
  if (st.composing) {
    const std::string committed = committed_segment(st.pre_comp, cur);
    st.composing = false;
    st.comp_text.clear();
    st.pre_comp.clear();
    batch.push_back({NV_TEXT_INPUT_EVENT_COMPOSITION_END, committed, true, {}});
  }
  const bool emitted = st.controlled.user_edited(cur);
  if (emitted) batch.push_back({NV_TEXT_INPUT_EVENT_CHANGE, cur, true, commit_user_change(st, cur, selection)});
  const bool await_verdict = emitted && host != nil && host.dispatchesSynchronously;
  st.awaiting_verdict = await_verdict;
  if (!batch.empty()) dispatch_text_events(host, node_id, batch);

  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  it->second.awaiting_verdict = false;

  bool wrote_back = clamped;
  if (emitted) {
    if (await_verdict) {
      if (const auto answer = read_live_app_value(host, node_id)) {
        auto &live = it->second;
        const bool snap = live.controlled.app_answered(answer->value, answer->value_gen);
        live.synced = true;
        if (snap) {
          live.last_committed = live.controlled.app_value();
          if (write_back != nil) {
            {
              const auto scope = live.controlled.host_write();
              write_back(nv::apple::nsstring_from_utf8_or_empty(live.controlled.app_value()));
            }
            live.spans_cache.invalidate();
            wrote_back = true;
            record_selection_baseline(node_id, live.view);
          }
        }
        sync_selection(node_id, live.view, answer->selection_start, answer->selection_end, answer->selection_gen, NO);
      }
      apply_pending_selection_if_needed(node_id, it->second.view, NO);
    }
    if (was_composing || wrote_back) reapply_spans(node_id, /*force=*/was_composing);
    return;
  }

  if (it->second.pending_app.has_value()) {
    const std::string deferred = std::move(*it->second.pending_app);
    const uint32_t deferred_gen = it->second.pending_value_gen.value_or(it->second.controlled.last_value_gen());
    it->second.pending_app.reset();
    it->second.pending_value_gen.reset();
    if ((!it->second.synced || deferred_gen != it->second.controlled.last_value_gen() ||
         deferred != it->second.controlled.app_value()) &&
        it->second.controlled.app_published_with_gen(deferred, deferred_gen, cur)) {
      it->second.synced = true;
      it->second.last_committed = deferred;
      if (write_back != nil) {
        {
          const auto scope = it->second.controlled.host_write();
          write_back(nv::apple::nsstring_from_utf8_or_empty(deferred));
        }
        it->second.spans_cache.invalidate();
        wrote_back = true;
        record_selection_baseline(node_id, it->second.view);
      }
    }
  }
  if (it->second.pending_selection_gen.has_value() && it->second.pending_selection.has_value()) {
    apply_pending_selection_if_needed(node_id, it->second.view, NO);
  }
  if (was_composing || wrote_back) reapply_spans(node_id, /*force=*/was_composing);
}

void TextInputPluginState::handle_focus(uint32_t node_id, BOOL focused) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  NvAppleComponentHost *host = it->second.host;
  if (it->second.focused == (focused == YES)) return;
  it->second.focused = (focused == YES);
  const bool close_comp = !focused && it->second.composing;
  if (close_comp) {
    it->second.composing = false;
    it->second.comp_text.clear();
    it->second.pre_comp.clear();
  }
  dispatch_focus_events(host, node_id, close_comp, focused == YES);
  if (!focused) {
#if TARGET_OS_OSX
    // On macOS, blurring an `NSTextField` detaches the shared field editor; re-apply spans onto
    // `attributedStringValue` so styled spans survive blur and IME-abort-on-blur.
    reapply_spans(node_id, /*force=*/true);
#else
    if (close_comp) reapply_spans(node_id, /*force=*/true);
#endif
  }
}

void TextInputPluginState::reapply_spans(uint32_t node_id, bool force) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  auto &st = it->second;
  NvPlatformView *view = st.view;
  if (view == nil || !st.base_style_synced || is_text_input_composing_ime(view)) return;
  if (!st.last_spans.has_value() && !st.spans_cache.has_spans) return;
  if (force) st.spans_cache.invalidate();
  const auto scope = st.controlled.host_write();
  apply_text_input_spans(view, st.last_style, st.last_spans ? &*st.last_spans : nullptr, st.secure, st.spans_cache);
  ++st.style_rev;
}

BOOL TextInputPluginState::handle_submit(uint32_t node_id, NSString *text, BOOL has_marked,
                                         std::optional<nv::text_input::TextSelection> selection) {
  if (has_marked) return NO;
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return NO;
  if (it->second.read_only || it->second.disabled) return NO;
  NvAppleComponentHost *host = it->second.host;
  const std::string cur = text.UTF8String ?: "";
  std::vector<TextEventSpec> batch;
  if (it->second.composing) {
    const std::string committed = committed_segment(it->second.pre_comp, cur);
    it->second.composing = false;
    it->second.comp_text.clear();
    it->second.pre_comp.clear();
    batch.push_back({NV_TEXT_INPUT_EVENT_COMPOSITION_END, committed, true, {}});
  }
  if (cur != it->second.last_committed && it->second.controlled.user_edited(cur)) {
    batch.push_back({NV_TEXT_INPUT_EVENT_CHANGE, cur, true, commit_user_change(it->second, cur, selection)});
  }
  batch.push_back({NV_TEXT_INPUT_EVENT_SUBMIT, cur, true, {}});
  dispatch_text_events(host, node_id, batch);
  return YES;
}

void TextInputPluginState::clear_node(uint32_t node_id) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  NvAppleComponentHost *host = it->second.host;
  const bool was_composing = it->second.composing;
  const bool was_focused = it->second.focused;
  nodes.erase(it);
  if (was_composing && was_focused) {
    dispatch_focus_events(host, node_id, /*close_composition=*/true, /*focused=*/false);
  } else if (was_composing) {
    dispatch_single_text_event(host, node_id, NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
  } else if (was_focused) {
    dispatch_focus_events(host, node_id, /*close_composition=*/false, /*focused=*/false);
  }
}

bool TextInputPluginState::is_composing(uint32_t node_id) const noexcept {
  const auto it = nodes.find(node_id);
  return it != nodes.end() && it->second.composing;
}

bool TextInputPluginState::is_read_only_or_disabled(uint32_t node_id) const noexcept {
  const auto it = nodes.find(node_id);
  return it != nodes.end() && (it->second.read_only || it->second.disabled);
}

uint32_t TextInputPluginState::max_length_of(uint32_t node_id) const noexcept {
  const auto it = nodes.find(node_id);
  return it != nodes.end() ? it->second.max_length : 0u;
}

}  // namespace nv::text_input::apple
