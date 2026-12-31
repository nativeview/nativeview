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

namespace nv::text_input::apple {

namespace {

std::string view_shown_utf8(NvPlatformView *view) {
  return read_text_input_value(view).UTF8String ?: "";
}

TextSelection changed_range(std::string_view before, std::string_view after) {
  if (before == after) return {};
  size_t prefix = 0u;
  const size_t min_len = std::min(before.size(), after.size());
  while (prefix < min_len && before[prefix] == after[prefix]) ++prefix;
  prefix = floor_utf8_char_boundary(after, prefix);
  size_t suffix = 0u;
  while (suffix < (before.size() - prefix) && suffix < (after.size() - prefix) &&
         before[before.size() - 1u - suffix] == after[after.size() - 1u - suffix]) {
    ++suffix;
  }
  while (suffix > 0u && (static_cast<uint8_t>(after[after.size() - suffix]) & 0xC0u) == 0x80u) --suffix;
  return {static_cast<uint32_t>(prefix), static_cast<uint32_t>(after.size() - suffix)};
}

uint32_t count_graphemes(NSString *s, uint32_t limit = UINT32_MAX) {
  if ([s canBeConvertedToEncoding:NSASCIIStringEncoding] && ![s containsString:@"\r\n"]) return (uint32_t)s.length;
  __block uint32_t n = 0u;
  [s enumerateSubstringsInRange:NSMakeRange(0u, s.length)
                        options:NSStringEnumerationByComposedCharacterSequences | NSStringEnumerationSubstringNotRequired
                     usingBlock:^(__unused NSString *a, NSRange b, __unused NSRange c, BOOL *stop) {
                       // Foundation can enumerate the two halves of CRLF separately.
                       const auto i = b.location;
                       if (i && [s characterAtIndex:i] == '\n' && [s characterAtIndex:i - 1] == '\r') return;
                       *stop = ++n > limit;
                     }];
  return n;
}

// Prefer the actual replacement over a shortest diff: an inserted character
// can equal the first character of the suffix. IME and whole-value updates
// can replace a different range, so verify both ends against the committed text.
TextSelection inserted_range(const AppleTextInputNodeState &st, std::string_view after,
                             std::optional<NSRange> edited) {
  const std::string_view before = st.last_committed;
  if (edited) {
    if (auto range = utf8_selection_from_nsrange(after, *edited)) {
      const auto [start, end] = *range;
      if (start + (after.size() - end) <= before.size() && before.starts_with(after.substr(0, start)) &&
          before.ends_with(after.substr(end))) return *range;
    }
  } else if (st.last_selection) {
    const auto [start, end] = st.last_selection->ordered();
    if (end <= before.size() && start + (before.size() - end) <= after.size() &&
        after.starts_with(before.substr(0, start)) && after.ends_with(before.substr(end))) {
      return {start, static_cast<uint32_t>(after.size() - (before.size() - end))};
    }
  }
  return changed_range(before, after);
}

NSRange excess_text(const AppleTextInputNodeState &st, NSString *__strong &text, std::optional<NSRange> &edited) {
  if (!st.max_length || text.length <= st.max_length) return {};
#if TARGET_OS_OSX
  NSUndoManager *history = ((NSTextField *)st.view).currentEditor.undoManager;
#else
  NSUndoManager *history = st.view.undoManager;
#endif
  if (history.isUndoing || history.isRedoing) return {};
  const std::string_view utf8 = text.UTF8String ?: "";
  if (utf8 == st.last_committed || count_graphemes(text, st.max_length) <= st.max_length) return {};
  const NSRange inserted = nsrange_from_utf8_selection(utf8, inserted_range(st, utf8, edited));
  NSUInteger cut = inserted.location, high = NSMaxRange(inserted);
  // Search whole clusters. A joiner or combining mark can change either
  // seam, so measure each candidate with both unedited sides attached.
  const auto splice = [&](NSUInteger end) {
    return [text stringByReplacingCharactersInRange:NSMakeRange(end, NSMaxRange(inserted) - end) withString:@""];
  };
  while (cut < high) {
    const NSRange cluster = [text rangeOfComposedCharacterSequenceAtIndex:cut + (high - cut) / 2];
    const auto end = std::min(high, NSMaxRange(cluster));
    if (count_graphemes(splice(end), st.max_length) <= st.max_length) cut = end;
    else high = std::max(cut, cluster.location);
  }
  // Foundation may expose a boundary inside CRLF. Removing text can also
  // put a retained CR directly before the untouched LF of the suffix.
  const auto lf = [&](NSUInteger i) { return i < text.length && [text characterAtIndex:i] == '\n'; };
  while (cut > inserted.location && [text characterAtIndex:cut - 1] == '\r' && (lf(cut) || lf(NSMaxRange(inserted)))) --cut;
  text = splice(cut);
  edited = NSMakeRange(inserted.location, cut - inserted.location);
  return NSMakeRange(cut, NSMaxRange(inserted) - cut);
}

// Every path that finishes an edit (including a silent IME end followed
// by submit or a frame) uses the same text, caret and ordered event batch.
struct TextBatch {
  NvAppleComponentHost *host;
  uint32_t node;
  uint64_t time = nv::host::steady_now_us();
  nv::host::OwnedEvents events{};
  std::string text{};
  bool clamped = false;

  void push(NvTextInputEvent event, std::string_view value, std::array<uint32_t, 6> words = {}) {
    if (host && node) {
      events.push_table_event_text(NV_TABLE_TEXT_INPUT_KEY, host.surfaceId, node, time, event, value, 0u, words);
    }
  }

  void dispatch(std::optional<bool> focus = std::nullopt) {
    if (!host || !node) return;
    if (focus == true) events.push_focus(host.surfaceId, node, time);
    if (focus == false) events.push_blur(host.surfaceId, node, time);
    if (!events.empty()) [host dispatchOwnedEvents:std::move(events)];
  }

  bool commit(AppleTextInputNodeState &st, NSString *value, std::optional<TextSelection> &selection,
              std::optional<NSRange> edited = std::nullopt) {
    NSString *kept = value;
    const NSRange excess = excess_text(st, kept, edited);
    clamped = excess.length != 0u;
    if (clamped) {
      const std::string_view shown = value.UTF8String ?: "";
      const std::string_view accepted = kept.UTF8String ?: "";
      // Repeated text can leave the entire prefix through the caret
      // unchanged. Keep the native advance in that case.
      if (selection && !(accepted == st.last_committed && accepted.starts_with(shown.substr(0, selection->max_offset())))) {
        const auto removed = utf16_range_to_text_selection(shown, excess.location, NSMaxRange(excess));
        const auto shift = [&](uint32_t p) {
          return p - (std::clamp(p, removed.anchor, removed.focus) - removed.anchor);
        };
        selection = TextSelection{shift(selection->anchor), shift(selection->focus)};
      }
      value = kept;
      if (NvPlatformView *view = st.view) {
        const auto scope = st.controlled.host_write();
        std::optional<NSRange> projected;
        if (selection) projected = nsrange_from_utf8_selection(accepted, *selection);
#if TARGET_OS_OSX
        NSTextView *editor = (NSTextView *)((NSTextField *)view).currentEditor;
        NSUndoManager *history = editor.undoManager;
        // A wholly rejected, independently coalesced mark has no edit to
        // redo. Roll back only that group, retaining earlier history.
        if (st.composing && accepted == st.last_committed && history == st.preedit_history && history.groupsByEvent &&
            editor.isCoalescingUndo && history.isUndoRegistrationEnabled && history.canUndo && history.groupingLevel <= 1) {
          // Let undo close its automatic event group so the next edit can open one.
          // Suppress redo only once the group is closed, before the inverse is recorded.
          NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
          id token = [center addObserverForName:NSUndoManagerWillUndoChangeNotification object:history queue:nil
                                    usingBlock:^(__unused NSNotification *note) { [history disableUndoRegistration]; }];
          @try { [history undo]; }
          @finally {
            [center removeObserver:token];
            if (!history.isUndoRegistrationEnabled) [history enableUndoRegistration];
          }
          if (projected) editor.selectedRange = *projected;
        } else
#endif
        {
          write_text_input_preserving_selection(view, kept, projected, excess);
        }
        st.spans_cache.invalidate();
        value = read_text_input_value(view);
        selection = read_text_input_selection(view, value.UTF8String ?: "");
      }
    }
    text = value.UTF8String ?: "";
    if (st.composing) {
      const auto [start, end] = inserted_range(st, text, edited);
      push(NV_TEXT_INPUT_EVENT_COMPOSITION_END, std::string_view(text).substr(start, end - start));
      st.composing = false;
      st.comp_text.clear();
    }
    if (text == st.last_committed || !st.controlled.user_edited(text)) return false;
    st.last_committed = text;
    if (st.pending_selection_gen) st.last_selection_gen = *st.pending_selection_gen;
    st.pending_selection_gen.reset();
    st.pending_selection.reset();
    std::array<uint32_t, 6> words{};
    if (selection) {
      const auto range = clamp_text_selection(text, *selection);
      st.last_selection = range.ordered();
      words = encode_selection_payload(range);
    }
    push(NV_TEXT_INPUT_EVENT_CHANGE, text, words);
    return true;
  }
};

struct LiveAppValue {
  std::string value;
  uint32_t value_gen, selection_start, selection_end, selection_gen;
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

}  // namespace

#if TARGET_OS_OSX
// Let TextKit register only the accepted edit with the field editor's undo manager.
BOOL AppleTextInputNodeState::should_change(NSTextView *editor, NSRange range, NSString *replacement) {
  // Never take ownership of an existing typing group or a caller-managed transaction.
  if (!composing && editor.hasMarkedText) {
    NSUndoManager *history = max_length ? editor.undoManager : nil;
    preedit_history = history.groupsByEvent && history.isUndoRegistrationEnabled && !history.groupingLevel &&
                      !editor.isCoalescingUndo ? history : nil;
  }
  if (!replacement.length || composing || editor.hasMarkedText) return YES;
  NSString *base = editor.string, *input = replacement;
  if (range.location > base.length || range.length > base.length - range.location) return YES;
  // Single-line NSCell replaces each newline code unit (two for CRLF).
  // Feed TextKit the final value before it records the undo operation.
  NSCharacterSet *breaks = NSCharacterSet.newlineCharacterSet;
  if (((NSTextField *)view).usesSingleLineMode && [input rangeOfCharacterFromSet:breaks].location != NSNotFound)
    input = [[input componentsSeparatedByCharactersInSet:breaks] componentsJoinedByString:@" "];
  if (max_length && base.length - range.length + input.length > max_length) {
    NSString *next = [base stringByReplacingCharactersInRange:range withString:input];
    std::optional<NSRange> inserted = NSMakeRange(range.location, input.length);
    if (excess_text(*this, next, inserted).length && inserted->location == range.location && inserted->length < input.length)
      input = [input substringToIndex:inserted->length];
  }
  if (input == replacement) return YES;
  if (input.length || range.length) {
    [editor insertText:input replacementRange:range];
  } else if (replacement.length <= base.length - range.location &&
             [base compare:replacement options:NSLiteralSearch range:NSMakeRange(range.location, replacement.length)] == NSOrderedSame) {
    editor.selectedRange = NSMakeRange(range.location + replacement.length, 0);
  }
  return NO;
}
#endif

BOOL should_allow_text_input_replacement(
    NSString *cur, NSRange r, NSString *rep, uint32_t max_len, BOOL marked) {
  if (max_len == 0u || marked || rep.length == 0u) return YES;
  NSString *base = cur ?: @"";
  if (r.location > base.length || r.length > base.length - r.location || count_graphemes(rep, 1u) > 1u) return YES;
  NSString *next = [base stringByReplacingCharactersInRange:r withString:rep];
  if (next.length <= max_len) return YES;
  const uint32_t nc = count_graphemes(next);
  return nc <= max_len || nc < count_graphemes(base);
}

bool TextInputPluginState::should_apply_app_text(NvAppleComponentHost *host, uint32_t node_id, NSString *value,
                                                 uint32_t value_gen, NSString *shown, BOOL has_marked,
                                                 std::optional<nv::text_input::TextSelection> live_selection) {
  auto it = nodes.try_emplace(node_id).first;
  auto &st = it->second;
  const std::string val_str = value.UTF8String ?: "";
  if (has_marked) {
    if (st.controlled.needs_publish_sync(val_str, value_gen)) st.controlled.defer_app_value(val_str, value_gen);
    else st.controlled.clear_pending_publish();
    return false;
  }
  if (st.composing) {
    TextBatch batch{host, node_id};
    const bool emitted = batch.commit(st, shown, live_selection);
    if (batch.clamped && st.view) shown = read_text_input_value(st.view);
    batch.dispatch();
    it = nodes.find(node_id);
    if (it == nodes.end()) return false;
    if (emitted) {
      it->second.controlled.defer_app_value(val_str, value_gen);
      return false;
    }
  }
  return it->second.controlled.app_published_with_gen(val_str, value_gen, shown.UTF8String ?: "");
}

void TextInputPluginState::sync_selection(uint32_t node_id, NvPlatformView *view, uint32_t sel_start,
                                          uint32_t sel_end, uint32_t sel_gen, BOOL has_marked) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  auto &st = it->second;
  if (sel_gen == 0u || sel_gen == st.last_selection_gen) {
    if (!sel_gen || st.pending_selection_gen) st.pending_selection.reset();
    st.last_selection_gen = sel_gen;
    st.pending_selection_gen.reset();
    return;
  }
  st.pending_selection = TextSelection{sel_start, sel_end};
  st.pending_selection_gen = sel_gen;
  apply_pending_selection_if_needed(node_id, view, has_marked);
}

void TextInputPluginState::apply_pending_selection_if_needed(uint32_t node_id, NvPlatformView *view, BOOL has_marked) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  auto &st = it->second;
  // Defer clamping until the composition or synchronous verdict decides the text.
  if (has_marked || st.composing || st.awaiting_verdict || !st.pending_selection) return;
  if (st.pending_selection_gen) st.last_selection_gen = *st.pending_selection_gen;
  st.pending_selection_gen.reset();
  const std::string shown = view_shown_utf8(view);
  st.pending_selection = clamp_text_selection(shown, *st.pending_selection);
  st.last_selection = st.pending_selection->ordered();
  const auto scope = st.controlled.host_write();
  if (write_text_input_selection(view, shown, *st.pending_selection)) st.pending_selection.reset();
}

void AppleTextInputNodeState::record_host_write() {
  NvPlatformView *control = view;
  if (control == nil || is_text_input_composing_ime(control)) return;
  spans_cache.invalidate();
  last_committed = view_shown_utf8(control);
  last_selection = read_text_input_selection(control, last_committed);
}

void AppleTextInputNodeState::write_app_value() {
  const auto scope = controlled.host_write();
  write_text_input_preserving_selection(view, nv::apple::nsstring_from_utf8_or_empty(controlled.app_value()));
  record_host_write();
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
    emit_selection_rect(node_id, kRectQueryLive, kRectQueryLive, 0u);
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
  emit_selection_rect(node_id, kRectQueryLive, kRectQueryLive, 0u);
}

void TextInputPluginState::handle_edit(uint32_t node_id, NSString *text, BOOL has_marked, NSString *marked_text,
                                       std::optional<TextSelection> selection, std::optional<NSRange> edited) {
  auto it0 = nodes.find(node_id);
  if (it0 == nodes.end()) return;
  NvAppleComponentHost *host = it0->second.host;
  auto &st = it0->second;
  if (st.controlled.writing()) return;

  TextBatch batch{host, node_id};
  const bool was_composing = st.composing;
  if (has_marked) {
    const std::string_view preedit = marked_text.UTF8String ?: "";
    if (!was_composing || preedit != st.comp_text) {
      st.composing = true;
      st.comp_text = preedit;
      batch.push(was_composing ? NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE : NV_TEXT_INPUT_EVENT_COMPOSITION_START, preedit);
      batch.dispatch();
    }
    emit_selection_rect(node_id, kRectQueryLive, kRectQueryLive, 0u);
    return;
  }

  const bool emitted = batch.commit(st, text, selection, edited);
  const auto &cur = batch.text;
  const bool clamped = batch.clamped;
  const bool await_verdict = emitted && host != nil && host.dispatchesSynchronously;
  st.awaiting_verdict = await_verdict;
  batch.dispatch();

  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  it->second.awaiting_verdict = false;

  bool wrote_back = clamped;
  if (emitted) {
    if (await_verdict) {
      if (const auto answer = read_live_app_value(host, node_id)) {
        auto &live = it->second;
        if (live.controlled.app_answered(answer->value, answer->value_gen)) {
          live.write_app_value();
          wrote_back = true;
        }
        sync_selection(node_id, live.view, answer->selection_start, answer->selection_end, answer->selection_gen, NO);
      }
      apply_pending_selection_if_needed(node_id, it->second.view, NO);
    }
    if (was_composing || wrote_back) reapply_spans(node_id, /*force=*/was_composing);
    return;
  }

  auto &live = it->second;
  const bool replay = live.controlled.replay_pending_publish(cur);
  if (replay) live.write_app_value();
  const bool controlled_selection = live.pending_selection_gen && live.pending_selection;
  if (controlled_selection) apply_pending_selection_if_needed(node_id, live.view, NO);
  if (was_composing || clamped || replay) reapply_spans(node_id, /*force=*/was_composing);
  // A clamp can reject the edit but advance the caret. No Change carried
  // that range, so compare it with the last one the application saw.
  if (!replay && !controlled_selection) handle_selection_change(node_id, cur, selection, NO);
}

void TextInputPluginState::handle_focus(uint32_t node_id, BOOL focused) {
  auto it = nodes.find(node_id);
  if (it == nodes.end()) return;
  NvAppleComponentHost *host = it->second.host;
  const bool changed = it->second.focused != (focused == YES);
  // AppKit may finish editing and immediately reselect the field. The
  // composition ends even if focus never left the control.
  const bool close_comp = it->second.composing && (!focused || !is_text_input_composing_ime(it->second.view));
  if (!changed && !close_comp) return;
  it->second.focused = (focused == YES);
  TextBatch batch{host, node_id};
  if (close_comp) {
    auto &live = it->second;
    live.composing = false;
    live.comp_text.clear();
    batch.push(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
    if (live.controlled.has_pending_publish()) {
      if (live.controlled.replay_pending_publish(view_shown_utf8(live.view))) {
        live.write_app_value();
      } else {
        // AppKit may have confirmed exactly the deferred value during blur.
        // The displayed baseline still changed even though no setter ran.
        live.record_host_write();
      }
    } else if (TARGET_OS_OSX && (live.disabled || live.read_only)) {
      // AppKit can copy the mark to the cell when editing becomes unavailable.
      // An empty composition end leaves the last accepted edit in effect.
      write_text_input_preserving_selection(live.view, nv::apple::nsstring_from_utf8_or_empty(live.last_committed));
    }
  }
  batch.dispatch(changed ? std::optional<bool>{focused == YES} : std::nullopt);
  // AppKit takes the editor's attributed text back into the cell on blur.
  if (close_comp || (TARGET_OS_OSX && !focused)) reapply_spans(node_id, true);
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
  TextBatch batch{it->second.host, node_id};
  batch.commit(it->second, text, selection);
  batch.push(NV_TEXT_INPUT_EVENT_SUBMIT, batch.text);
  batch.dispatch();
  if (auto after = nodes.find(node_id);
      after != nodes.end() && !after->second.multiline && after->second.blur_on_submit && after->second.focused) {
    if (NvPlatformView *view = after->second.view) {
#if TARGET_OS_OSX
      if (NSWindow *window = view.window) [window makeFirstResponder:nil];
#else
      [view resignFirstResponder];
#endif
    }
  }
  return YES;
}

void TextInputPluginState::clear_node(uint32_t node_id) {
  auto node = nodes.extract(node_id);
  if (node.empty()) return;
  auto &st = node.mapped();
  TextBatch batch{st.host, node_id};
  if (st.composing) batch.push(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
  batch.dispatch(st.focused ? std::optional<bool>{false} : std::nullopt);
}

bool TextInputPluginState::is_composing(uint32_t node_id) const noexcept {
  const auto it = nodes.find(node_id);
  return it != nodes.end() && it->second.composing;
}

AppleTextInputNodeState *TextInputPluginState::editable_node(uint32_t node_id) noexcept {
  const auto it = nodes.find(node_id);
  if (it == nodes.end() || it->second.read_only || it->second.disabled) return nullptr;
  return &it->second;
}

}  // namespace nv::text_input::apple
