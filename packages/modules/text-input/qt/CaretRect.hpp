// Qt 6 Widgets (`QLineEdit`/`QPlainTextEdit`) & Quick (`NvQtQuickTextInputItem`) caret/selection
// bounding-rect geometry in surface logical coordinates for `TextInputEvent::SelectionRect`.
#pragma once

#include <nv/qt/text.hpp>
#include <nv/text_input/offsets.hpp>
#include <nv/text_input/qt/spans.hpp>
#include <nv/text_input/rect.hpp>

#include <QFontMetricsF>
#include <QLineEdit>
#include <QPlainTextEdit>
#include <QPointF>
#include <QRectF>
#include <QStyle>
#include <QStyleOptionFrame>
#include <QTextBlock>
#include <QTextOption>
#include <QTextCursor>
#include <QTextLayout>
#include <QWidget>

#include <algorithm>
#include <cmath>
#include <limits>
#include <optional>
#include <string_view>

namespace nv::text_input_qt {

/// Unions exact visual x-extents for the strictly half-open character range `[a, b)` on `ln`,
/// sampling every cursor position across mixed-BiDi runs (with an O(1) fallback for huge lines).
inline void union_qtextline_range_x(const QTextLayout& tl, const QTextLine& ln, int a, int b, float x_origin,
                                    float& min_x, float& max_x) {
  if (a >= b) return;
  const int ls = ln.textStart();
  const int le = ls + ln.textLength();
  if (a <= ls && b >= le && (b - a) > 512) {
    const QRectF nr = ln.naturalTextRect();
    min_x = std::min(min_x, x_origin + static_cast<float>(nr.left()));
    max_x = std::max(max_x, x_origin + static_cast<float>(nr.right()));
    return;
  }
  int p = a;
  for (int steps = 0; p < b && steps < 512; ++steps) {
    const float x0 = x_origin + static_cast<float>(ln.cursorToX(p, QTextLine::Leading));
    const float x1 = x_origin + static_cast<float>(ln.cursorToX(p, QTextLine::Trailing));
    min_x = std::min({min_x, x0, x1});
    max_x = std::max({max_x, x0, x1});
    const int next = tl.nextCursorPosition(p);
    p = next > p ? next : (p + 1);
  }
  if (p < b) {
    const QRectF nr = ln.naturalTextRect();
    min_x = std::min(min_x, x_origin + static_cast<float>(nr.left()));
    max_x = std::max(max_x, x_origin + static_cast<float>(nr.right()));
  }
}

/// Builds the single canonical `QTextLayout` shared by `NvQtQuickTextInputItem::paint()` and
/// `measure_qt_quick_selection_rect()` (handling secure masking of both text and preedit, rich
/// formatting spans, wrap width, alignment, and line positioning).
inline void build_qt_quick_text_layout(QTextLayout& tl, const QString& edit, const QString& preedit,
                                       const nv::qt::QtTextStyle& style, const QRectF& content, bool multiline,
                                       bool secure, int caret16, const QList<QTextLayout::FormatRange>& spans,
                                       bool splice_preedit, QString& out_shown, int& out_preedit_len) {
  out_shown = secure ? QString(edit.size(), QChar(0x2022)) : edit;
  const int safe_caret = std::clamp(caret16, 0, static_cast<int>(out_shown.size()));
  out_preedit_len = 0;
  if (splice_preedit && !preedit.isEmpty()) {
    const QString shown_pre = secure ? QString(preedit.size(), QChar(0x2022)) : preedit;
    out_shown.insert(safe_caret, shown_pre);
    out_preedit_len = static_cast<int>(shown_pre.size());
  }
  if (multiline) out_shown.replace(QChar(u'\n'), QChar::LineSeparator);

  tl.setText(out_shown);
  tl.setFont(style.font);
  if (!secure && !spans.isEmpty()) {
    tl.setFormats(out_preedit_len > 0 ? shift_format_ranges_for_preedit(spans, safe_caret, out_preedit_len) : spans);
  }
  QTextOption opt;
  opt.setWrapMode(multiline ? QTextOption::WrapAtWordBoundaryOrAnywhere : QTextOption::NoWrap);
  opt.setAlignment(style.align);
  tl.setTextOption(opt);
  tl.beginLayout();
  qreal y = 0.0;
  // Always use the actual content width so `NoWrap` preserves center/right alignment on single-line text.
  const qreal line_w = std::max(1.0, content.width());
  while (true) {
    QTextLine ln = tl.createLine();
    if (!ln.isValid()) break;
    ln.setLineWidth(line_w);
    ln.setPosition(QPointF(0.0, y));
    y += ln.height();
  }
  tl.endLayout();
}

/// Computes single-line horizontal scroll offset keeping `caret_pos` visible inside `content.width()`.
[[nodiscard]] inline qreal compute_qt_quick_scroll_x(const QTextLayout& tl, int caret_pos, const QRectF& content,
                                                     bool multiline) {
  if (multiline || tl.lineCount() == 0 || content.width() <= 2.0) return 0.0;
  const QTextLine ln = tl.lineAt(0);
  const qreal cx = ln.cursorToX(caret_pos);
  const qreal avail = content.width() - 2.0;
  if (cx > avail) return cx - avail;
  if (cx < 0.0) return cx;
  return 0.0;
}

/// Measures UTF-8 byte range `[lo_u8, hi_u8]` on a `QLineEdit` or `QPlainTextEdit` into logical
/// coordinates relative to `root_widget`.
[[nodiscard]] inline std::optional<nv::text_input::TextSelectionRect> measure_qt_widget_selection_rect(
    QWidget* widget, QWidget* root_widget, QLineEdit* line, QPlainTextEdit* text_edit, std::string_view displayed,
    uint32_t lo_u8, uint32_t hi_u8, bool secure, bool composing, uint32_t query_gen) {
  if (widget == nullptr || !widget->isVisible()) return std::nullopt;
  QWidget* ref = root_widget != nullptr ? root_widget : widget->window();
  if (ref == nullptr) return std::nullopt;
  const QPoint top_left = widget->mapTo(ref, QPoint(0, 0));
  const float fx = static_cast<float>(top_left.x());
  const float fy = static_cast<float>(top_left.y());
  const float fw = static_cast<float>(std::max(0, widget->width()));
  const float fh = static_cast<float>(std::max(0, widget->height()));
  const bool rtl = widget->layoutDirection() == Qt::RightToLeft;
  const bool is_range = lo_u8 < hi_u8;
  const int lo16 = static_cast<int>(nv::text_input::utf8_byte_to_utf16_offset(displayed, lo_u8));
  const int hi16 = static_cast<int>(nv::text_input::utf8_byte_to_utf16_offset(displayed, hi_u8));

  if (text_edit != nullptr) {
    QWidget* vp = text_edit->viewport();
    const QPoint vp_origin = vp != nullptr ? vp->mapTo(ref, QPoint(0, 0)) : top_left;
    const int doc_max = std::max(0, text_edit->document()->characterCount() - 1);
    const int p_lo = std::clamp(lo16, 0, doc_max);
    const int p_hi = std::clamp(hi16, p_lo, doc_max);
    const auto cursor_box = [&](int pos) {
      QTextCursor c = text_edit->textCursor();
      c.setPosition(pos);
      const QRect r = text_edit->cursorRect(c);
      const float x = static_cast<float>(vp_origin.x() + r.left());
      const float y = static_cast<float>(vp_origin.y() + r.top());
      return std::array<float, 4>{x, y, x + std::max(2.0f, static_cast<float>(r.width())),
                                  y + std::max(1.0f, static_cast<float>(r.height()))};
    };
    const auto b0 = cursor_box(p_lo);
    if (!is_range) {
      return nv::text_input::finalize_selection_rect(b0[0], b0[1], b0[2] - b0[0], b0[3] - b0[1], fx, fy, fw, fh,
                                                     false, rtl, composing, query_gen);
    }
    // Union actual visual selection fragments per `QTextLine` from `p_lo` to `p_hi`.
    float min_x = std::numeric_limits<float>::infinity();
    float min_y = std::numeric_limits<float>::infinity();
    float max_x = -std::numeric_limits<float>::infinity();
    float max_y = -std::numeric_limits<float>::infinity();
    QTextBlock blk = text_edit->document()->findBlock(p_lo);
    while (blk.isValid() && blk.position() < p_hi) {
      const int b_start = blk.position();
      const int b_len = std::max(0, blk.length() - 1);
      const int seg_s = std::max(p_lo - b_start, 0);
      const int seg_e = std::min(p_hi - b_start, b_len);
      if (const QTextLayout* tl = blk.layout(); tl != nullptr && tl->lineCount() > 0 && seg_s < seg_e) {
        for (int li = 0; li < tl->lineCount(); ++li) {
          const QTextLine ln = tl->lineAt(li);
          const int ls = ln.textStart();
          const int le = ls + ln.textLength();
          const int a = std::max(seg_s, ls);
          const int b = std::min(seg_e, le);
          if (a >= b) continue;  // strictly half-open `[ls, le)` intersection
          const auto ba = cursor_box(b_start + a);
          const float line_x_origin = ba[0] - static_cast<float>(ln.cursorToX(a, QTextLine::Leading));
          union_qtextline_range_x(*tl, ln, a, b, line_x_origin, min_x, max_x);
          min_y = std::min(min_y, ba[1]);
          max_y = std::max(max_y, ba[3]);
        }
      } else if (seg_s < seg_e) {
        const auto ba = cursor_box(b_start + seg_s);
        const auto bb = cursor_box(b_start + seg_e);
        min_x = std::min({min_x, ba[0], bb[0]});
        max_x = std::max({max_x, ba[2], bb[2]});
        min_y = std::min({min_y, ba[1], bb[1]});
        max_y = std::max({max_y, ba[3], bb[3]});
      }
      blk = blk.next();
    }
    if (!std::isfinite(min_x)) {
      const auto b1 = cursor_box(p_hi);
      min_x = std::min(b0[0], b1[0]);
      max_x = std::max(b0[2], b1[2]);
      min_y = std::min(b0[1], b1[1]);
      max_y = std::max(b0[3], b1[3]);
    }
    return nv::text_input::finalize_selection_rect(min_x, min_y, max_x - min_x, max_y - min_y, fx, fy, fw, fh, true,
                                                   rtl, composing, query_gen);
  }

  if (line != nullptr) {
    const QString raw = line->text();
    const QFontMetricsF fm(line->font());
    const float line_h = std::max(1.0f, static_cast<float>(fm.height()));
    const QRect im_r = line->inputMethodQuery(Qt::ImCursorRectangle).toRect();
    if (!is_range && query_gen == 0u && line->hasFocus() && im_r.isValid() && im_r.height() > 0) {
      return nv::text_input::finalize_selection_rect(fx + static_cast<float>(im_r.left()),
                                                     fy + static_cast<float>(im_r.top()),
                                                     std::max(2.0f, static_cast<float>(im_r.width())),
                                                     static_cast<float>(im_r.height()), fx, fy, fw, fh, false, rtl,
                                                     composing, query_gen);
    }
    QStyleOptionFrame opt;
    opt.initFrom(line);
    opt.rect = line->rect();
    opt.lineWidth = line->hasFrame() ? line->style()->pixelMetric(QStyle::PM_DefaultFrameWidth, &opt, line) : 0;
    const QRect cr = line->style()->subElementRect(QStyle::SE_LineEditContents, &opt, line);
    const float content_l = static_cast<float>(cr.left());
    const float content_w = std::max(1.0f, static_cast<float>(cr.width()));
    const QString shown = secure ? QString(raw.size(), QChar(0x2022)) : raw;
    QTextLayout tl(shown, line->font());
    QTextOption to(line->alignment());
    to.setWrapMode(QTextOption::NoWrap);
    to.setTextDirection(line->layoutDirection());
    tl.setTextOption(to);
    tl.beginLayout();
    QTextLine qln = tl.createLine();
    if (qln.isValid()) {
      qln.setLineWidth(static_cast<double>(content_w));
      qln.setPosition(QPointF(0.0, 0.0));
    }
    tl.endLayout();
    const int n = static_cast<int>(shown.size());
    const int a = std::clamp(lo16, 0, n);
    const int b = std::clamp(hi16, 0, n);
    float scroll_x = 0.0f;
    if (qln.isValid() && im_r.isValid() && im_r.height() > 0) {
      const int cur_pos = std::clamp(line->cursorPosition(), 0, n);
      scroll_x = static_cast<float>(qln.cursorToX(cur_pos)) - static_cast<float>(im_r.left() - cr.left());
    }
    const float tx = fx + content_l - scroll_x;
    const float inner_y = fy + static_cast<float>(cr.top()) +
                          std::max(0.0f, (static_cast<float>(cr.height()) - line_h) * 0.5f);
    if (!qln.isValid()) {
      return nv::text_input::finalize_selection_rect(tx, inner_y, is_range ? 0.0f : 2.0f, line_h, fx, fy, fw, fh,
                                                     is_range, rtl, composing, query_gen);
    }
    if (!is_range) {
      const float cx = tx + static_cast<float>(qln.cursorToX(a));
      return nv::text_input::finalize_selection_rect(cx, inner_y, 2.0f, line_h, fx, fy, fw, fh, false, rtl, composing,
                                                     query_gen);
    }
    float min_x = std::numeric_limits<float>::infinity(), max_x = -std::numeric_limits<float>::infinity();
    union_qtextline_range_x(tl, qln, a, b, tx, min_x, max_x);
    if (!std::isfinite(min_x)) {
      const float x0 = tx + static_cast<float>(qln.cursorToX(a));
      const float x1 = tx + static_cast<float>(qln.cursorToX(b));
      min_x = std::min(x0, x1);
      max_x = std::max(x0, x1);
    }
    return nv::text_input::finalize_selection_rect(min_x, inner_y, max_x - min_x, line_h, fx, fy, fw, fh, true, rtl,
                                                   composing, query_gen);
  }
  return std::nullopt;
}

/// Measures wrapped/RTL/bullet-masked caret or selection union for `NvQtQuickTextInputItem` using
/// the exact `build_qt_quick_text_layout` shared with `paint()`.
[[nodiscard]] inline nv::text_input::TextSelectionRect measure_qt_quick_selection_rect(
    const QString& edit, const QString& preedit, const nv::qt::QtTextStyle& style, const QRectF& content,
    const QPointF& origin, bool multiline, bool secure, int caret16,
    const QList<QTextLayout::FormatRange>& spans, uint32_t lo_u8, uint32_t hi_u8, std::string_view utf8,
    bool is_live, bool composing, uint32_t query_gen) {
  const float fx = static_cast<float>(origin.x() + content.left());
  const float fy = static_cast<float>(origin.y() + content.top());
  const float fw = static_cast<float>(std::max(0.0, content.width()));
  const float fh = static_cast<float>(std::max(0.0, content.height()));
  const int safe_caret = std::clamp(caret16, 0, static_cast<int>(edit.size()));
  QTextLayout tl;
  QString shown;
  int pre_len = 0;
  build_qt_quick_text_layout(tl, edit, preedit, style, content, multiline, secure, safe_caret, spans, is_live, shown,
                             pre_len);

  int lo16 = std::clamp(static_cast<int>(nv::text_input::utf8_byte_to_utf16_offset(utf8, lo_u8)), 0, int(edit.size()));
  int hi16 = std::clamp(static_cast<int>(nv::text_input::utf8_byte_to_utf16_offset(utf8, hi_u8)), 0, int(edit.size()));
  if (pre_len > 0) {
    if (lo16 >= safe_caret) lo16 += pre_len;
    if (hi16 >= safe_caret) hi16 += pre_len;
  }
  const bool is_range = lo_u8 < hi_u8;
  const bool rtl = tl.lineCount() > 0 && shown.isRightToLeft();
  const float scroll_x = static_cast<float>(compute_qt_quick_scroll_x(tl, safe_caret + pre_len, content, multiline));
  const float tx = fx - scroll_x;
  if (tl.lineCount() == 0) {
    const float lh = std::max(1.0f, static_cast<float>(QFontMetricsF(style.font).height()));
    return nv::text_input::finalize_selection_rect(fx, fy, 2.0f, lh, fx, fy, fw, fh, is_range, rtl, composing,
                                                   query_gen);
  }
  if (!is_range) {
    const QTextLine ln = tl.lineForTextPosition(lo16);
    const float cx = tx + static_cast<float>(ln.cursorToX(lo16));
    const float cy = fy + static_cast<float>(ln.y());
    return nv::text_input::finalize_selection_rect(cx, cy, 2.0f, std::max(1.0f, static_cast<float>(ln.height())), fx,
                                                   fy, fw, fh, false, rtl, composing, query_gen);
  }
  float min_x = std::numeric_limits<float>::infinity(), min_y = std::numeric_limits<float>::infinity();
  float max_x = -std::numeric_limits<float>::infinity(), max_y = -std::numeric_limits<float>::infinity();
  for (int i = 0; i < tl.lineCount(); ++i) {
    const QTextLine ln = tl.lineAt(i);
    const int ls = ln.textStart();
    const int le = ls + ln.textLength();
    const int a = std::max(lo16, ls);
    const int b = std::min(hi16, le);
    if (a >= b) continue;  // strictly half-open `[ls, le)` intersection
    union_qtextline_range_x(tl, ln, a, b, tx, min_x, max_x);
    min_y = std::min(min_y, fy + static_cast<float>(ln.y()));
    max_y = std::max(max_y, fy + static_cast<float>(ln.y() + ln.height()));
  }
  if (!std::isfinite(min_x)) {
    const QTextLine ln = tl.lineForTextPosition(hi16);
    min_x = tx + static_cast<float>(ln.cursorToX(hi16));
    max_x = min_x + 2.0f;
    min_y = fy + static_cast<float>(ln.y());
    max_y = min_y + std::max(1.0f, static_cast<float>(ln.height()));
  }
  return nv::text_input::finalize_selection_rect(min_x, min_y, max_x - min_x, max_y - min_y, fx, fy, fw, fh, true, rtl,
                                                 composing, query_gen);
}

}  // namespace nv::text_input_qt
