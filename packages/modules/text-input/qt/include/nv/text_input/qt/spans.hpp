// Shared Qt 6 `nv.res.text_input_spans` formatting helpers for Qt Widgets (`QLineEdit` +
// `QPlainTextEdit` `QSyntaxHighlighter`) and Qt Quick (`NvQtQuickTextInputItem` `QTextLayout`).
#pragma once

#include <nv/text_input/spans.hpp>

#include <QColor>
#include <QFont>
#include <QList>
#include <QSyntaxHighlighter>
#include <QTextCharFormat>
#include <QTextLayout>

#include <cstdint>
#include <span>
#include <string>
#include <string_view>

class QLineEdit;
class QTextDocument;

namespace nv::text_input_qt {

/// Cached applied span state shared across Qt Widgets (`QLineEdit` / `QPlainTextEdit`) and Qt Quick.
struct AppliedQtSpans {
  uint32_t spans_res = 0u;
  uint64_t content_hash = 0u;
  std::string applied_text;
  QFont applied_font;
  bool crlf_normalized = false;
  bool synced = false;
  bool active = false;
  qreal hscroll = 0.0;
  QList<QTextLayout::FormatRange> formats;

  void clear() noexcept {
    spans_res = 0u;
    content_hash = 0u;
    applied_text.clear();
    applied_font = QFont();
    crlf_normalized = false;
    synced = false;
    active = false;
    hscroll = 0.0;
    formats.clear();
  }
};

/// Builds a `QTextCharFormat` for one decoded `TextInputSpan`.
[[nodiscard]] QTextCharFormat make_span_char_format(const nv::text_input::TextInputSpan& span,
                                                    const QFont& base_font);

/// Maps decoded UTF-8 spans onto UTF-16 `QTextLayout::FormatRange` entries for `text_utf8`.
[[nodiscard]] QList<QTextLayout::FormatRange> build_span_format_ranges(
    std::string_view text_utf8, std::span<const nv::text_input::TextInputSpan> spans, const QFont& base_font,
    bool crlf_normalized = false);

/// Shifts (and splits, if straddling `caret`) UTF-16 format ranges around an inserted IME preedit
/// substring of length `preedit_len` at `caret`.
[[nodiscard]] QList<QTextLayout::FormatRange> shift_format_ranges_for_preedit(
    const QList<QTextLayout::FormatRange>& ranges, int caret, int preedit_len);

/// Updates `state` from `(secure, spans_res, decoded, displayed_text_utf8, font, crlf_normalized)`.
/// Returns `true` when `state.formats` changed (including becoming empty).
[[nodiscard]] bool sync_qt_spans(bool secure, uint32_t spans_res,
                                 const nv::text_input::DecodedTextInputSpans* decoded,
                                 std::string_view displayed_text_utf8, const QFont& base_font,
                                 AppliedQtSpans& state, bool crlf_normalized = false);

/// Non-undo-polluting `QSyntaxHighlighter` applying UTF-16 `FormatRange`s across `QTextDocument` blocks.
class NvTextInputSpanHighlighter final : public QSyntaxHighlighter {
 public:
  explicit NvTextInputSpanHighlighter(QTextDocument* doc);

  void set_ranges(const QList<QTextLayout::FormatRange>& ranges);
  void clear_ranges();

  [[nodiscard]] const QList<QTextLayout::FormatRange>& ranges() const noexcept { return ranges_; }

 protected:
  void highlightBlock(const QString& text) override;

 private:
  QList<QTextLayout::FormatRange> ranges_;
};

/// Paints a single-line `QLineEdit` with styled `span_formats` using native `PE_PanelLineEdit`
/// chrome + `QTextLayout` (selection highlight + caret). Caller invokes this only when spans are
/// active, non-empty, non-secure, and no IME composition is active; `hscroll` persists the
/// horizontal scroll offset across frames with `QLineEdit`-matching viewport hysteresis.
void paint_line_edit_with_spans(QLineEdit& edit, const QList<QTextLayout::FormatRange>& span_formats,
                                const QColor& default_text_color, qreal& hscroll);

}  // namespace nv::text_input_qt
