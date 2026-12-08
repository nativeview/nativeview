// Shared presets, `nv.res.text_input_spans` builder, and `NV02` frame writer shared by the
// standalone Qt 6 Widgets and GTK4 `text-input` showcases.
#pragma once

#include <nv/host/nv02_writer.hpp>
#include <nv/text_input/controlled.hpp>
#include <nv/text_input/hints.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>

#include <algorithm>
#include <array>
#include <cctype>
#include <cstdint>
#include <iostream>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace nv::text_input::showcase {

inline constexpr uint32_t kRootId = 1u;
inline constexpr uint32_t kInputNodeId = 2u;
inline constexpr uint32_t kSpansResId = 600u;

enum class FieldPreset : uint8_t {
  PlainText = 0,
  Email = 1,
  Password = 2,
  Multiline = 3,
  StyledSpans = 4,
};

inline constexpr std::array<FieldPreset, 5> kAllPresets = {
    FieldPreset::PlainText,
    FieldPreset::Email,
    FieldPreset::Password,
    FieldPreset::Multiline,
    FieldPreset::StyledSpans,
};

struct PresetSpec {
  const char* label;
  const char* initial_value;
  const char* placeholder;
  uint8_t input_kind;
  uint8_t input_mode;
  std::optional<uint8_t> autofill;
  bool secure;
  bool multiline;
  bool read_only;
  bool enable_spans;
};

[[nodiscard]] constexpr PresetSpec preset_spec(FieldPreset preset) noexcept {
  switch (preset) {
    case FieldPreset::PlainText:
      return {
          "Plain Text",
          "Ada Lovelace",
          "Enter full name",
          NV_INPUT_KIND_TEXT,
          NV_INPUT_MODE_TEXT,
          NV_AUTOFILL_HINT_NAME,
          false,
          false,
          false,
          false,
      };
    case FieldPreset::Email:
      return {
          "Email",
          "ada@nativeview.dev",
          "name@example.com",
          NV_INPUT_KIND_EMAIL,
          NV_INPUT_MODE_EMAIL,
          NV_AUTOFILL_HINT_EMAIL,
          false,
          false,
          false,
          false,
      };
    case FieldPreset::Password:
      return {
          "Password",
          "hunter2-secret",
          "Enter passphrase",
          NV_INPUT_KIND_PASSWORD,
          NV_INPUT_MODE_TEXT,
          NV_AUTOFILL_HINT_CURRENT_PASSWORD,
          true,
          // Deliberately true to verify `effective_multiline == false` for secure inputs.
          true,
          false,
          false,
      };
    case FieldPreset::Multiline:
      return {
          "Multiline",
          "Line 1: NativeView Engine\nLine 2: Zero-VDOM NodeStore\nLine 3: Native desktop parity",
          "Write multiline notes...",
          NV_INPUT_KIND_TEXT,
          NV_INPUT_MODE_TEXT,
          std::nullopt,
          false,
          true,
          false,
          false,
      };
    case FieldPreset::StyledSpans:
      return {
          "Styled Spans",
          "deploy nv.text_input @urgent old_api",
          "Type keywords like deploy, nv.text_input, @urgent, old_api",
          NV_INPUT_KIND_TEXT,
          NV_INPUT_MODE_TEXT,
          std::nullopt,
          false,
          false,
          false,
          true,
      };
  }
  return preset_spec(FieldPreset::PlainText);
}

[[nodiscard]] inline const char* effective_mode_label(bool secure, uint8_t input_kind,
                                                      bool multiline) noexcept {
  if (is_secure_input(secure, input_kind)) return "password (single-line)";
  return multiline ? "multiline" : "single-line";
}

[[nodiscard]] inline std::vector<TextInputSpan> build_showcase_spans(std::string_view text) {
  std::vector<TextInputSpan> raw;
  auto push_token = [&](std::string_view token, uint32_t color, uint32_t bg, uint16_t weight,
                        uint16_t flags) {
    const size_t pos = text.find(token);
    if (pos == std::string_view::npos) return;
    raw.push_back(TextInputSpan{
        .start_byte = static_cast<uint32_t>(pos),
        .end_byte = static_cast<uint32_t>(pos + token.size()),
        .color_rgba = color,
        .background_rgba = bg,
        .font_weight = weight,
        .flags = flags,
    });
  };

  push_token("deploy", host::rgba(14u, 116u, 144u, 255u), 0u, 700u, 0u);
  push_token("nv.text_input", host::rgba(250u, 204u, 21u, 255u),
             host::rgba(30u, 41u, 59u, 255u), 0u, NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE);
  push_token("@urgent", host::rgba(225u, 29u, 72u, 255u), 0u, 0u,
             NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE);
  push_token("old_api", host::rgba(100u, 116u, 139u, 255u), 0u, 0u,
             NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH);

  // Fallback for arbitrary user text: highlight the first whitespace-delimited token.
  if (raw.empty() && !text.empty()) {
    size_t end = 0u;
    while (end < text.size() && !std::isspace(static_cast<unsigned char>(text[end]))) ++end;
    if (end > 0u) {
      raw.push_back(TextInputSpan{
          .start_byte = 0u,
          .end_byte = static_cast<uint32_t>(end),
          .color_rgba = host::rgba(14u, 116u, 144u, 255u),
          .background_rgba = host::rgba(224u, 242u, 254u, 255u),
          .font_weight = 700u,
          .flags = NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE,
      });
    }
  }

  // Canonicalize: sort by `start_byte` and drop any overlapping span so wire decode always passes.
  std::sort(raw.begin(), raw.end(), [](const TextInputSpan& a, const TextInputSpan& b) {
    return a.start_byte < b.start_byte || (a.start_byte == b.start_byte && a.end_byte < b.end_byte);
  });
  std::vector<TextInputSpan> out;
  uint32_t prev_end = 0u;
  for (const TextInputSpan& s : raw) {
    if (s.start_byte < s.end_byte && (out.empty() || s.start_byte >= prev_end)) {
      out.push_back(s);
      prev_end = s.end_byte;
    }
  }
  return out;
}

struct ShowcaseState {
  FieldPreset preset = FieldPreset::PlainText;
  std::string value;
  std::string placeholder;
  uint8_t input_kind = NV_INPUT_KIND_TEXT;
  uint8_t input_mode = NV_INPUT_MODE_TEXT;
  std::optional<uint8_t> autofill;
  bool secure = false;
  bool multiline = false;
  bool read_only = false;
  bool enable_spans = false;
  uint32_t value_gen = 1u;
  uint32_t change_count = 0u;
  uint32_t submit_count = 0u;
  std::string last_submitted;

  ShowcaseState() { apply_preset(FieldPreset::PlainText); }

  void apply_preset(FieldPreset p) {
    preset = p;
    const PresetSpec s = preset_spec(p);
    value = s.initial_value;
    placeholder = s.placeholder;
    input_kind = s.input_kind;
    input_mode = s.input_mode;
    autofill = s.autofill;
    secure = s.secure;
    multiline = s.multiline;
    read_only = s.read_only;
    enable_spans = s.enable_spans;
    ++value_gen;
  }

  void reset_value() {
    value = preset_spec(preset).initial_value;
    ++value_gen;
  }

  void clear_value() {
    value.clear();
    ++value_gen;
  }

  [[nodiscard]] bool effective_secure() const noexcept {
    return is_secure_input(secure, input_kind);
  }

  [[nodiscard]] bool effective_multiline() const noexcept {
    return multiline && !effective_secure();
  }
};

/// Writes the full showcase scene (`kRootId` -> `kInputNodeId`) into `w` for the current `state`.
inline void write_showcase_scene(host::Nv02Writer& w, const ShowcaseState& state, bool create_nodes,
                                 float width = 520.0f) {
  if (create_nodes) {
    w.create(kRootId);
    w.create(kInputNodeId);
    const uint32_t kids[] = {kInputNodeId};
    w.set_children(kRootId, kids);
    w.set(kRootId, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND,
          host::rgba(248u, 250u, 252u, 255u));
    w.set(kInputNodeId, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND,
          host::rgba(255u, 255u, 255u, 255u));
    w.set_events(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
                 NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SUBMIT);
  }

  const float height = state.effective_multiline() ? 132.0f : 44.0f;
  w.set(kInputNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, host::length_points(width));
  w.set(kInputNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, host::length_points(height));
  w.set_f32(kInputNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);

  (void)w.set_str(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, state.value);
  (void)w.set_str(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER,
                  state.placeholder);
  w.set_bool(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE,
             state.multiline);
  w.set_bool(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, state.secure);
  w.set_bool(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_READ_ONLY,
             state.read_only);
  w.set(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_INPUT_KIND, state.input_kind);
  w.set(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_INPUT_MODE, state.input_mode);
  if (state.autofill) {
    w.set(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_AUTOFILL, *state.autofill);
  } else {
    w.set_none(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_AUTOFILL);
  }
  w.set(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE_GEN, state.value_gen);

  if (state.enable_spans) {
    const std::vector<TextInputSpan> spans = build_showcase_spans(state.value);
    if (!spans.empty()) {
      w.define_resource(kSpansResId, kTextInputSpansKind, encode_text_input_spans(spans));
      w.set(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansResId);
      return;
    }
  }
  w.set(kInputNodeId, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, 0u);
}

/// Portable C++ core invariants verified before toolkit-specific widget/pixel checks.
[[nodiscard]] inline bool run_portable_core_self_test() {
  ShowcaseState st;
  st.apply_preset(FieldPreset::Password);
  if (!st.effective_secure() || st.effective_multiline()) {
    std::cerr << "FAIL: Password preset must enforce effective_secure=true, effective_multiline=false\n";
    return false;
  }

  st.apply_preset(FieldPreset::StyledSpans);
  const auto spans = build_showcase_spans(st.value);
  if (spans.size() != 4u) {
    std::cerr << "FAIL: StyledSpans preset expected 4 spans, got " << spans.size() << "\n";
    return false;
  }
  const auto encoded = encode_text_input_spans(spans);
  const auto decoded = decode_text_input_spans(encoded);
  if (!decoded || decoded->spans != spans) {
    std::cerr << "FAIL: encode/decode_text_input_spans round-trip mismatch\n";
    return false;
  }

  // Reordered keywords still produce canonical non-overlapping sorted spans.
  const auto reordered = build_showcase_spans("old_api @urgent deploy");
  if (reordered.size() != 3u || !decode_text_input_spans(encode_text_input_spans(reordered))) {
    std::cerr << "FAIL: reordered showcase spans did not canonicalize\n";
    return false;
  }

  // Fallback span highlights arbitrary custom text.
  const auto fallback = build_showcase_spans("custom message");
  if (fallback.size() != 1u || fallback[0].start_byte != 0u || fallback[0].end_byte != 6u) {
    std::cerr << "FAIL: fallback showcase span mismatch\n";
    return false;
  }
  return true;
}

}  // namespace nv::text_input::showcase
