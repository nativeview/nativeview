// Shared Qt 6 `nv.res.text_input_spans` formatting implementation.
#include <nv/text_input/qt/spans.hpp>

#include <nv/qt/text.hpp>

#include <QBrush>
#include <QFontInfo>
#include <QLineEdit>
#include <QPainter>
#include <QPalette>
#include <QStyle>
#include <QStyleOptionFrame>
#include <QTextBlock>
#include <QTextDocument>

#include <algorithm>
#include <vector>

namespace nv::text_input_qt {

namespace {

using nv::text_input::DecodedTextInputSpans;
using nv::text_input::TextInputSpan;
using nv::text_input::Utf16SpanRange;
using nv::text_input::map_spans_to_utf16;
using nv::text_input::span_rgba_a;
using nv::text_input::span_rgba_b;
using nv::text_input::span_rgba_g;
using nv::text_input::span_rgba_r;

[[nodiscard]] QString monospace_family() {
  static QString cached;
  if (cached.isEmpty()) {
    QFont probe(QStringLiteral("monospace"));
    probe.setStyleHint(QFont::Monospace);
    cached = QFontInfo(probe).family();
    if (cached.isEmpty()) cached = QStringLiteral("monospace");
  }
  return cached;
}

[[nodiscard]] QColor span_qcolor(uint32_t rgba) noexcept {
  return QColor(span_rgba_r(rgba), span_rgba_g(rgba), span_rgba_b(rgba), span_rgba_a(rgba));
}

}  // namespace

QTextCharFormat make_span_char_format(const TextInputSpan& span, const QFont& base_font) {
  QTextCharFormat fmt;
  (void)base_font;
  if (span.has_color()) fmt.setForeground(QBrush(span_qcolor(span.color_rgba)));
  if (span.has_background()) fmt.setBackground(QBrush(span_qcolor(span.background_rgba)));
  if (span.font_weight != 0u) fmt.setFontWeight(std::clamp<int>(span.font_weight, 1, 1000));
  if (span.italic()) fmt.setFontItalic(true);
  if (span.underline()) fmt.setFontUnderline(true);
  if (span.strikethrough()) fmt.setFontStrikeOut(true);
  if (span.monospace()) {
    fmt.setFontFamilies({monospace_family()});
    fmt.setFontFixedPitch(true);
  }
  return fmt;
}

QList<QTextLayout::FormatRange> build_span_format_ranges(std::string_view text_utf8,
                                                         std::span<const TextInputSpan> spans,
                                                         const QFont& base_font, bool crlf_normalized) {
  QList<QTextLayout::FormatRange> out;
  const std::vector<Utf16SpanRange> mapped = map_spans_to_utf16(text_utf8, spans, crlf_normalized);
  out.reserve(static_cast<qsizetype>(mapped.size()));
  for (const Utf16SpanRange& r : mapped) {
    QTextLayout::FormatRange fr;
    fr.start = static_cast<int>(r.start_u16);
    fr.length = static_cast<int>(r.end_u16 - r.start_u16);
    fr.format = make_span_char_format(r.style, base_font);
    out.push_back(std::move(fr));
  }
  return out;
}

QList<QTextLayout::FormatRange> shift_format_ranges_for_preedit(const QList<QTextLayout::FormatRange>& ranges,
                                                                int caret, int preedit_len) {
  if (preedit_len <= 0 || ranges.isEmpty()) return ranges;
  QList<QTextLayout::FormatRange> out;
  out.reserve(ranges.size() + 1);
  for (const QTextLayout::FormatRange& r : ranges) {
    const int end = r.start + r.length;
    if (end <= caret) {
      out.push_back(r);
    } else if (r.start >= caret) {
      QTextLayout::FormatRange shifted = r;
      shifted.start += preedit_len;
      out.push_back(std::move(shifted));
    } else {
      QTextLayout::FormatRange left = r;
      left.length = caret - r.start;
      out.push_back(std::move(left));
      QTextLayout::FormatRange right = r;
      right.start = caret + preedit_len;
      right.length = end - caret;
      out.push_back(std::move(right));
    }
  }
  return out;
}

bool sync_qt_spans(bool secure, uint32_t spans_res, const DecodedTextInputSpans* decoded,
                   std::string_view displayed_text_utf8, const QFont& base_font, AppliedQtSpans& state,
                   bool crlf_normalized) {
  if (secure || spans_res == 0u || decoded == nullptr || decoded->spans.empty() || displayed_text_utf8.empty()) {
    const bool had = state.active || !state.formats.isEmpty();
    state.clear();
    return had;
  }
  if (state.synced && state.spans_res == spans_res && state.content_hash == decoded->content_hash &&
      state.crlf_normalized == crlf_normalized && state.applied_text == displayed_text_utf8 &&
      state.applied_font == base_font) {
    return false;
  }
  QList<QTextLayout::FormatRange> next =
      build_span_format_ranges(displayed_text_utf8, decoded->spans, base_font, crlf_normalized);
  const bool next_active = !next.isEmpty();
  const bool changed = (state.active != next_active) || (next_active && !nv::qt::formats_equal(state.formats, next));
  state.spans_res = spans_res;
  state.content_hash = decoded->content_hash;
  state.applied_text.assign(displayed_text_utf8);
  state.applied_font = base_font;
  state.crlf_normalized = crlf_normalized;
  state.synced = true;
  state.active = next_active;
  state.formats = std::move(next);
  return changed;
}

NvTextInputSpanHighlighter::NvTextInputSpanHighlighter(QTextDocument* doc) : QSyntaxHighlighter(doc) {}

void NvTextInputSpanHighlighter::set_ranges(const QList<QTextLayout::FormatRange>& ranges) {
  if (nv::qt::formats_equal(ranges_, ranges)) return;
  ranges_ = ranges;
  rehighlight();
}

void NvTextInputSpanHighlighter::clear_ranges() {
  if (ranges_.isEmpty()) return;
  ranges_.clear();
  rehighlight();
}

void NvTextInputSpanHighlighter::highlightBlock(const QString& text) {
  if (ranges_.isEmpty() || text.isEmpty()) return;
  const int block_start = currentBlock().position();
  const int block_end = block_start + static_cast<int>(text.size());
  const auto it = std::lower_bound(
      ranges_.begin(), ranges_.end(), block_start,
      [](const QTextLayout::FormatRange& r, int pos) { return r.start + r.length <= pos; });
  for (auto cur = it; cur != ranges_.end() && cur->start < block_end; ++cur) {
    const int lo = std::max(cur->start, block_start);
    const int hi = std::min(cur->start + cur->length, block_end);
    if (hi > lo) setFormat(lo - block_start, hi - lo, cur->format);
  }
}

void paint_line_edit_with_spans(QLineEdit& edit, const QList<QTextLayout::FormatRange>& span_formats,
                                const QColor& default_text_color, qreal& hscroll) {
  QPainter p(&edit);
  QStyleOptionFrame panel;
  panel.initFrom(&edit);
  panel.lineWidth = edit.hasFrame() ? edit.style()->pixelMetric(QStyle::PM_DefaultFrameWidth, &panel, &edit) : 0;
  panel.midLineWidth = 0;
  panel.state |= QStyle::State_Sunken;
  if (edit.isReadOnly()) panel.state |= QStyle::State_ReadOnly;
  panel.features = QStyleOptionFrame::None;
  edit.style()->drawPrimitive(QStyle::PE_PanelLineEdit, &panel, &p, &edit);

  QRect r = edit.style()->subElementRect(QStyle::SE_LineEditContents, &panel, &edit);
  r = r.marginsRemoved(edit.textMargins());
  if (r.isEmpty()) return;
  p.setClipRect(r);

  const QString text = edit.text();
  QTextLayout layout(text, edit.font());
  QList<QTextLayout::FormatRange> formats = span_formats;
  if (edit.hasSelectedText()) {
    const int sel_start = edit.selectionStart();
    const int sel_len = static_cast<int>(edit.selectedText().size());
    if (sel_start >= 0 && sel_len > 0) {
      QTextLayout::FormatRange sel;
      sel.start = sel_start;
      sel.length = sel_len;
      const QPalette::ColorGroup cg = edit.hasFocus() ? QPalette::Active : QPalette::Inactive;
      sel.format.setBackground(edit.palette().brush(cg, QPalette::Highlight));
      sel.format.setForeground(edit.palette().brush(cg, QPalette::HighlightedText));
      formats.push_back(std::move(sel));
    }
  }
  layout.setFormats(formats);
  layout.beginLayout();
  QTextLine line = layout.createLine();
  if (line.isValid()) line.setLineWidth(1.0e7);
  layout.endLayout();
  if (!line.isValid()) return;

  const int cursor_pos = std::clamp(edit.cursorPosition(), 0, static_cast<int>(text.size()));
  const qreal cursor_x = line.cursorToX(cursor_pos);
  const qreal text_w = line.naturalTextWidth();
  const qreal avail_w = static_cast<qreal>(r.width());
  qreal dx = 0.0;
  if (text_w <= avail_w) {
    hscroll = 0.0;
    if (edit.alignment() & Qt::AlignHCenter) {
      dx = (avail_w - text_w) * 0.5;
    } else if (edit.alignment() & Qt::AlignRight) {
      dx = avail_w - text_w;
    }
  } else {
    // Maintain stateful horizontal scroll matching `QLineEdit`'s own viewport hysteresis so
    // stepping the caret left/right inside an overflowing input never jumps or drops tail spans.
    constexpr qreal kCaretMargin = 2.0;
    const qreal max_scroll = std::max<qreal>(0.0, text_w - avail_w + kCaretMargin);
    if (cursor_x < hscroll) {
      hscroll = cursor_x;
    } else if (cursor_x - hscroll > std::max<qreal>(1.0, avail_w - kCaretMargin)) {
      hscroll = cursor_x - std::max<qreal>(1.0, avail_w - kCaretMargin);
    }
    hscroll = std::clamp(hscroll, 0.0, max_scroll);
    dx = -hscroll;
  }
  const qreal dy = (static_cast<qreal>(r.height()) - line.height()) * 0.5;
  const QPointF origin(static_cast<qreal>(r.left()) + dx, static_cast<qreal>(r.top()) + dy);

  p.setPen(default_text_color.isValid() ? default_text_color : edit.palette().color(QPalette::Text));
  layout.draw(&p, origin);
  if (edit.hasFocus() && !edit.isReadOnly()) {
    layout.drawCursor(&p, origin, cursor_pos, 1);
  }
}

}  // namespace nv::text_input_qt
