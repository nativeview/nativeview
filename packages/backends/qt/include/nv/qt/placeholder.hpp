#pragma once

#include <nv/host/runtime_session.hpp>
#include <nv/host/text_lines.hpp>
#include <nv/qt/text.hpp>

#include <QAbstractTextDocumentLayout>
#include <QFontMetricsF>
#include <QGlyphRun>
#include <QPainter>
#include <QPainterPath>
#include <QTextBlock>
#include <QTextCursor>
#include <QTextDocument>
#include <QTextFormat>
#include <QTextLayout>
#include <QTextObjectInterface>

#include <algorithm>
#include <cmath>
#include <limits>
#include <span>

namespace nv::qt::detail {

inline constexpr int kDecoProp = QTextFormat::UserProperty + 1;
inline constexpr int kBaselineShiftProp = QTextFormat::UserProperty + 2;
inline constexpr int kPlaceholderWidthProp = QTextFormat::UserProperty + 3;
inline constexpr int kPlaceholderHeightProp = QTextFormat::UserProperty + 4;
inline constexpr int kPlaceholderAlignProp = QTextFormat::UserProperty + 5;
/// The `host::TextLines` of a run with a color, thickness or offset of its lines.
inline constexpr int kLineSetProp = QTextFormat::UserProperty + 6;
inline constexpr int kLineColorProp = QTextFormat::UserProperty + 7;
inline constexpr int kLineThicknessProp = QTextFormat::UserProperty + 8;
inline constexpr int kLineOffsetProp = QTextFormat::UserProperty + 9;
inline constexpr int kLineFontSizeProp = QTextFormat::UserProperty + 10;
inline constexpr int kLineMaskProp = QTextFormat::UserProperty + 11;
inline constexpr int kLineBgProp = QTextFormat::UserProperty + 12;
inline constexpr int kPlaceholderObjectType = QTextFormat::UserObject + 1;

inline void stroke_qt_rule(QPainter& p, qreal x0, qreal x1, qreal y, uint8_t style, const QColor& col, qreal thick) {
  if (x1 <= x0) return;
  QPen pen(col, thick);
  if (style == NV_TEXT_DECORATION_STYLE_DOUBLE) {
    const qreal off = std::max<qreal>(1.5, thick * 1.4) * 0.5;
    p.setPen(pen);
    p.drawLine(QPointF(x0, y - off), QPointF(x1, y - off));
    p.drawLine(QPointF(x0, y + off), QPointF(x1, y + off));
    return;
  }
  if (style == NV_TEXT_DECORATION_STYLE_DOTTED) { pen.setStyle(Qt::DotLine); p.setPen(pen); p.drawLine(QPointF(x0, y), QPointF(x1, y)); return; }
  if (style == NV_TEXT_DECORATION_STYLE_DASHED) { pen.setStyle(Qt::DashLine); p.setPen(pen); p.drawLine(QPointF(x0, y), QPointF(x1, y)); return; }
  if (style == NV_TEXT_DECORATION_STYLE_WAVY) {
    QPainterPath wave;
    const qreal amp = std::max<qreal>(1.5, thick * 1.25), half = std::max<qreal>(3.0, thick * 2.5);
    wave.moveTo(x0, y);
    for (qreal x = x0, sgn = 1.0; x < x1; sgn = -sgn) {
      const qreal nx = std::min(x + half, x1);
      wave.quadTo((x + nx) * 0.5, y + sgn * amp, nx, y);
      x = nx;
    }
    p.setPen(pen);
    p.drawPath(wave);
    return;
  }
  p.setPen(pen);
  p.drawLine(QPointF(x0, y), QPointF(x1, y));
}

inline void set_own_lines(QTextCharFormat& f, const host::TextLines& t) {
  f.setProperty(kLineMaskProp, static_cast<int>((static_cast<uint32_t>(t.lines) << 8u) | static_cast<uint32_t>(t.style)));
  f.setProperty(kLineSetProp, static_cast<int>(t.set));
  f.setProperty(kLineColorProp, t.rgba);
  f.setProperty(kLineThicknessProp, static_cast<double>(t.thickness));
  f.setProperty(kLineOffsetProp, static_cast<double>(t.offset));
  f.setProperty(kLineFontSizeProp, static_cast<double>(t.font_size));
}

inline host::TextLines own_lines(const QTextFormat& f) {
  const int packed = f.intProperty(kLineMaskProp);
  return host::TextLines{static_cast<uint8_t>((packed >> 8) & 0xFF), static_cast<uint8_t>(packed & 0xFF),
                         static_cast<uint8_t>(f.intProperty(kLineSetProp)), f.property(kLineColorProp).toUInt(),
                         static_cast<float>(f.doubleProperty(kLineThicknessProp)), static_cast<float>(f.doubleProperty(kLineOffsetProp)),
                         static_cast<float>(f.doubleProperty(kLineFontSizeProp))};
}

inline void collect_line_visual_intervals(const QTextLine& line, int s, int e, host::VisualIntervals& out) {
  out.clear();
  if (e <= s) return;
  for (const QGlyphRun& gr : line.glyphRuns(s, e - s)) {
    const QRectF br = gr.boundingRect();
    if (br.width() > 0.0) out.add(static_cast<float>(br.left()), static_cast<float>(br.right()));
  }
  out.sort_and_merge(0.5f);
}

/// `ascent`: height of the line of text over `baseline`.
inline void draw_own_lines(QPainter& p, qreal x0, qreal x1, qreal baseline, qreal ascent, const host::TextLines& t) {
  if (x1 <= x0 || (t.rgba >> 24u) == 0u) return;
  const QColor col = qcolor(t.rgba);
  const qreal dpr = p.device() != nullptr ? p.device()->devicePixelRatioF() : 1.0, pixel = 1.0 / std::max<qreal>(dpr, 1.0);
  host::for_each_text_rule(t, static_cast<float>(-ascent), static_cast<float>(pixel), [&](float down, const host::TextLineStroke& s) {
    const qreal y = baseline + down, thick = s.thickness;
    if (t.style == NV_TEXT_DECORATION_STYLE_SOLID || t.style == NV_TEXT_DECORATION_STYLE_DOUBLE) {
      const qreal row = std::round((y - thick * 0.5) / pixel) * pixel;
      p.fillRect(QRectF(x0, row, x1 - x0, std::max<qreal>(1.0, std::round(thick / pixel)) * pixel), col);
    } else {
      stroke_qt_rule(p, x0, x1, y, t.style, col, thick);
    }
  });
}

inline void draw_extra_deco_span(QPainter& p, qreal x0, qreal x1, qreal baseline, qreal ascent, const QFont& font,
                                 const QColor& col, uint8_t deco, uint8_t dstyle, bool behind) {
  if (x1 <= x0 || deco == 0u || dstyle == NV_TEXT_DECORATION_STYLE_SOLID) return;
  const QFontMetricsF fm(font);
  const qreal thick = std::max<qreal>(1.0, fm.lineWidth());
  if (behind) {
    if (dstyle == NV_TEXT_DECORATION_STYLE_DOUBLE && (deco & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
      const qreal y2 = baseline + fm.underlinePos() + std::max<qreal>(2.0, thick * 2.0);
      p.setPen(QPen(col, thick));
      p.drawLine(QPointF(x0, y2), QPointF(x1, y2));
    }
    if ((deco & NV_TEXT_DECORATION_OVERLINE) != 0u) stroke_qt_rule(p, x0, x1, baseline - ascent + thick * 0.5, dstyle, col, thick);
  } else if ((deco & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) {
    stroke_qt_rule(p, x0, x1, baseline - fm.strikeOutPos(), dstyle, col, thick);
  }
}

inline bool formats_have_baseline_shift(const QList<QTextLayout::FormatRange>& formats) noexcept {
  for (const auto& fr : formats) {
    if (fr.format.hasProperty(kBaselineShiftProp) && fr.format.doubleProperty(kBaselineShiftProp) != 0.0) return true;
  }
  return false;
}

inline bool formats_have_own_lines(const QList<QTextLayout::FormatRange>& formats) noexcept {
  return std::any_of(formats.begin(), formats.end(), [](const auto& fr) { return fr.format.hasProperty(kLineSetProp); });
}

inline bool formats_have_deferred_bg(const QList<QTextLayout::FormatRange>& formats) noexcept {
  return std::any_of(formats.begin(), formats.end(), [](const auto& fr) { return fr.format.hasProperty(kLineBgProp); });
}

inline bool formats_have_extra_deco(const QList<QTextLayout::FormatRange>& formats) noexcept {
  return std::any_of(formats.begin(), formats.end(), [](const auto& fr) { return fr.format.hasProperty(kDecoProp); });
}

/// Lays `elided` out on a single aligned line positioned on the baseline of `last`.
inline QTextLine layout_elided_line(QTextLayout& elided_layout, const QList<QTextLayout::FormatRange>& elided_formats,
                                    const QtTextStyle& style, const QTextLine& last, qreal avail) {
  QTextOption opt;
  opt.setWrapMode(QTextOption::NoWrap);
  opt.setAlignment(style.align);
  elided_layout.setTextOption(opt);
  if (!elided_formats.isEmpty()) elided_layout.setFormats(elided_formats);
  elided_layout.beginLayout();
  QTextLine line = elided_layout.createLine();
  if (line.isValid()) {
    line.setLineWidth(avail);
    line.setPosition(QPointF(0.0, last.y() + last.ascent() - line.ascent()));
  }
  elided_layout.endLayout();
  return line;
}

/// Slices layout-absolute `formats` onto the elided tail string beginning at `ls`, extending the
/// trailing run (or the first overlapping run when only "…" fits) across the ellipsis glyph.
inline QList<QTextLayout::FormatRange> build_elided_formats(
    const QList<QTextLayout::FormatRange>& formats, int ls, const QString& elided) {
  QList<QTextLayout::FormatRange> out;
  if (formats.isEmpty() || elided.isEmpty()) return out;
  const int elided_len = static_cast<int>(elided.size());
  const bool has_ellipsis = elided.endsWith(QChar(0x2026));
  const int kept_len = has_ellipsis ? elided_len - 1 : elided_len;
  out.reserve(formats.size());
  for (const auto& fr : formats) {
    const int rs = std::max(0, fr.start - ls);
    const int re = std::min(kept_len, fr.start + fr.length - ls);
    if (re > rs) out.push_back(QTextLayout::FormatRange{rs, re - rs, fr.format});
  }
  if (has_ellipsis) {
    if (!out.isEmpty() && out.back().start + out.back().length == kept_len) {
      ++out.back().length;
    } else {
      for (const auto& fr : formats) {
        if (fr.start <= ls && ls < fr.start + fr.length) {
          out.push_back(QTextLayout::FormatRange{kept_len, 1, fr.format});
          break;
        }
      }
    }
  }
  return out;
}

inline qreal text_lines_reach(const QList<QTextLayout::FormatRange>& formats) noexcept {
  qreal reach = 0.0;
  for (const auto& fr : formats) {
    if (fr.format.hasProperty(kLineSetProp)) {
      reach = std::max<qreal>(reach, static_cast<qreal>(own_lines(fr.format).reach()));
    }
  }
  return reach;
}

/// Draws the own lines of `line` that lie behind its glyphs (painting deferred inline backgrounds
/// strictly before behind-glyph lines), or those over them, across disjoint BiDi visual intervals.
inline void draw_own_lines_of(QPainter& p, const QTextLine& line, const QList<QTextLayout::FormatRange>& formats,
                              QPointF origin, bool behind) {
  thread_local host::VisualIntervals iv;
  const int ls = line.textStart(), le = ls + line.textLength();
  if (behind) {
    for (const auto& fr : formats) {
      const int s = std::max(ls, fr.start), e = std::min(le, fr.start + fr.length);
      if (e <= s || !fr.format.hasProperty(kLineBgProp)) continue;
      const uint32_t bg_rgba = fr.format.property(kLineBgProp).toUInt();
      if ((bg_rgba >> 24u) == 0u) continue;
      const QColor bg = qcolor(bg_rgba);
      collect_line_visual_intervals(line, s, e, iv);
      for (const host::VisualInterval& span : iv.items) {
        p.fillRect(QRectF(origin.x() + span.x0, origin.y() + line.y(), span.x1 - span.x0, line.height()), bg);
      }
    }
  }
  const uint8_t mask = behind ? host::kLinesBehindText : uint8_t{NV_TEXT_DECORATION_LINE_THROUGH};
  for (const auto& fr : formats) {
    const int s = std::max(ls, fr.start), e = std::min(le, fr.start + fr.length);
    if (e <= s || !fr.format.hasProperty(kLineSetProp)) continue;
    host::TextLines t = own_lines(fr.format);
    t.lines &= mask;
    if (t.lines == 0u || (t.rgba >> 24u) == 0u) continue;
    const qreal shift = fr.format.hasProperty(kBaselineShiftProp) ? fr.format.doubleProperty(kBaselineShiftProp) : 0.0;
    collect_line_visual_intervals(line, s, e, iv);
    for (const host::VisualInterval& span : iv.items) {
      draw_own_lines(p, origin.x() + span.x0, origin.x() + span.x1, origin.y() + line.y() + line.ascent() - shift,
                     line.ascent(), t);
    }
  }
}

/// Draws non-solid extra decorations (`kDecoProp`, excluding bits handled by `kLineSetProp`) across BiDi intervals,
/// split into behind-glyph (`DOUBLE` second underline bar, styled overlines) and over-glyph (`LINE_THROUGH`).
inline void draw_extra_deco_of(QPainter& p, const QTextLine& line, const QList<QTextLayout::FormatRange>& formats,
                               QPointF origin, const QColor& fallback_color, bool behind) {
  thread_local host::VisualIntervals iv;
  const int ls = line.textStart(), le = ls + line.textLength();
  const qreal baseline = origin.y() + line.y() + line.ascent();
  const uint8_t mask = behind ? host::kLinesBehindText : uint8_t{NV_TEXT_DECORATION_LINE_THROUGH};
  for (const auto& fr : formats) {
    if (!fr.format.hasProperty(kDecoProp)) continue;
    const uint32_t packed = static_cast<uint32_t>(fr.format.intProperty(kDecoProp));
    const uint8_t deco = static_cast<uint8_t>(((packed >> 8u) & 0xFFu) & mask);
    if (deco == 0u) continue;
    const int s = std::max(ls, fr.start), e = std::min(le, fr.start + fr.length);
    if (e <= s) continue;
    const QColor col = fr.format.hasProperty(QTextFormat::ForegroundBrush) ? fr.format.foreground().color() : fallback_color;
    collect_line_visual_intervals(line, s, e, iv);
    for (const host::VisualInterval& span : iv.items) {
      draw_extra_deco_span(p, origin.x() + span.x0, origin.x() + span.x1, baseline, line.ascent(), fr.format.font(), col,
                           deco, static_cast<uint8_t>(packed & 0xFFu), behind);
    }
  }
}

inline bool formats_have_placeholder(const QList<QTextLayout::FormatRange>& formats) noexcept {
  for (const auto& fr : formats) {
    if (fr.format.objectType() == kPlaceholderObjectType) return true;
  }
  return false;
}

/// Draws `line` run-by-run via `QTextLine::glyphRuns` when any run has a paint-only baseline shift
/// (preserving unshifted line height while raising superscripts / lowering subscripts).
inline void draw_line_with_shifts(const QTextLine& line, const QList<QTextLayout::FormatRange>& formats,
                                  const QtTextStyle& style, QPainter& p, QPointF origin) {
  const int ls = line.textStart(), le = ls + line.textLength();
  for (const auto& fr : formats) {
    const int s = std::max(ls, fr.start), e = std::min(le, fr.start + fr.length);
    if (e <= s) continue;
    if (fr.format.objectType() == kPlaceholderObjectType) continue;
    const qreal shift = fr.format.hasProperty(kBaselineShiftProp) ? fr.format.doubleProperty(kBaselineShiftProp) : 0.0;
    if (fr.format.hasProperty(QTextFormat::BackgroundBrush)) {
      const QColor bg = fr.format.background().color();
      if (bg.alpha() > 0) {
        thread_local host::VisualIntervals iv;
        collect_line_visual_intervals(line, s, e, iv);
        for (const host::VisualInterval& span : iv.items) {
          p.fillRect(QRectF(origin.x() + span.x0, origin.y() + line.y(), span.x1 - span.x0, line.height()), bg);
        }
      }
    }
    const QColor fg = fr.format.hasProperty(QTextFormat::ForegroundBrush) ? fr.format.foreground().color() : style.color;
    if (fg.alpha() == 0) continue;
    const QFont run_font = (fr.format.hasProperty(QTextFormat::FontFamily) ||
                            fr.format.hasProperty(QTextFormat::FontPixelSize))
                               ? fr.format.font() : style.font;
    const bool has_ul = run_font.underline() || fr.format.fontUnderline();
    const bool has_ol = run_font.overline() || fr.format.fontOverline();
    const bool has_st = run_font.strikeOut() || fr.format.fontStrikeOut();
    const int extra_deco = fr.format.hasProperty(kDecoProp) ? fr.format.intProperty(kDecoProp) : 0;
    const uint8_t dstyle = extra_deco != 0 ? static_cast<uint8_t>(extra_deco & 0xFF) : NV_TEXT_DECORATION_STYLE_SOLID;
    const uint8_t dmask = extra_deco != 0 ? static_cast<uint8_t>((extra_deco >> 8) & 0xFF) : 0u;
    const bool has_behind = has_ul || has_ol || (dmask & host::kLinesBehindText) != 0u;
    const bool has_over = has_st || (dmask & NV_TEXT_DECORATION_LINE_THROUGH) != 0u;
    thread_local host::VisualIntervals iv;
    const qreal base_y = origin.y() + line.y() + line.ascent() - shift;
    const QFontMetricsF fm(run_font);
    const qreal thick = std::max<qreal>(1.0, fm.lineWidth());
    if (has_behind || has_over) collect_line_visual_intervals(line, s, e, iv);
    if (has_behind) {
      for (const host::VisualInterval& span : iv.items) {
        const qreal lo = origin.x() + span.x0, hi = origin.x() + span.x1;
        if (has_ul || (dmask & NV_TEXT_DECORATION_UNDERLINE) != 0u) stroke_qt_rule(p, lo, hi, base_y + fm.underlinePos(), dstyle, fg, thick);
        if (has_ol || (dmask & NV_TEXT_DECORATION_OVERLINE) != 0u) stroke_qt_rule(p, lo, hi, base_y - fm.ascent() + thick * 0.5, dstyle, fg, thick);
      }
    }
    p.setPen(fg);
    const QPointF draw_pos(origin.x(), origin.y() - shift);
    for (const QGlyphRun& gr : line.glyphRuns(s, e - s)) {
      p.drawGlyphRun(draw_pos, gr);
    }
    if (has_over) {
      for (const host::VisualInterval& span : iv.items) {
        stroke_qt_rule(p, origin.x() + span.x0, origin.x() + span.x1, base_y - fm.strikeOutPos(), dstyle, fg, thick);
      }
    }
  }
}

/// Populates `doc` with `text` + `formats`, registering `handler` for inline widget placeholders.
/// Baseline shifts stay in `kBaselineShiftProp` (never `setBaselineOffset`) so superscripts do not
/// inflate line-box height when painted alongside inline widgets.
inline void configure_placeholder_doc(QTextDocument& doc, QObject* handler, const QString& text,
                                      const QList<QTextLayout::FormatRange>& formats, const QtTextStyle& style,
                                      qreal width, QTextOption::WrapMode wrap_mode) {
  doc.setDocumentMargin(0.0);
  doc.setDefaultFont(style.font);
  QTextOption opt;
  opt.setWrapMode(wrap_mode);
  opt.setAlignment(style.justify ? Qt::AlignJustify : style.align);
  doc.setDefaultTextOption(opt);
  if (auto* dl = doc.documentLayout(); dl != nullptr && handler != nullptr) {
    dl->registerHandler(kPlaceholderObjectType, handler);
  }
  QTextCursor cur(&doc);
  if (formats.isEmpty()) {
    QTextCharFormat cf;
    cf.setFont(style.font);
    cf.setForeground(style.color);
    cur.insertText(text, cf);
  } else {
    for (const auto& fr : formats) {
      if (fr.start < 0 || fr.length <= 0 || fr.start + fr.length > text.size()) continue;
      cur.insertText(text.mid(fr.start, fr.length), fr.format);
    }
  }
  doc.setTextWidth(std::isfinite(width) && width >= 0.0 ? width : -1.0);
}

inline QSizeF paint_placeholder_doc(QObject* handler, const QString& text,
                                    const QList<QTextLayout::FormatRange>& formats, const QtTextStyle& style,
                                    qreal width, QTextOption::WrapMode wrap_mode, QPainter* painter, QPointF origin) {
  QTextDocument doc;
  configure_placeholder_doc(doc, handler, text, formats, style, width, wrap_mode);
  if (painter != nullptr) {
    if (formats_have_baseline_shift(formats) || formats_have_own_lines(formats)) {
      const QAbstractTextDocumentLayout* dl = doc.documentLayout();
      for (QTextBlock blk = doc.begin(); blk.isValid(); blk = blk.next()) {
        const QTextLayout* lay = blk.layout();
        if (lay == nullptr) continue;
        const QPointF blk_origin = origin + (dl != nullptr ? dl->blockBoundingRect(blk).topLeft() : QPointF{});
        const int blk_pos = blk.position();
        QList<QTextLayout::FormatRange> local_formats;
        for (const auto& fr : formats) {
          const int s = std::max(fr.start, blk_pos);
          const int e = std::min(fr.start + fr.length, blk_pos + blk.length());
          if (e <= s) continue;
          QTextLayout::FormatRange lf = fr;
          lf.start = s - blk_pos;
          lf.length = e - s;
          local_formats.push_back(std::move(lf));
        }
        for (int li = 0; li < lay->lineCount(); ++li) {
          draw_own_lines_of(*painter, lay->lineAt(li), local_formats, blk_origin, true);
          draw_line_with_shifts(lay->lineAt(li), local_formats, style, *painter, blk_origin);
          draw_own_lines_of(*painter, lay->lineAt(li), local_formats, blk_origin, false);
        }
      }
    } else {
      painter->save();
      painter->translate(origin);
      doc.drawContents(painter);
      painter->restore();
    }
  }
  return QSizeF(doc.idealWidth(), doc.size().height());
}

/// Extracts exact paragraph-local `(x, y, width, height)` for each `U+FFFC` placeholder from the
/// laid-out `QTextDocument` so runtime widget rects match Qt's wrapped/RTL placeholder holes.
inline QSizeF layout_placeholder_doc(QObject* handler, const QString& text,
                                     const QList<QTextLayout::FormatRange>& formats,
                                     std::span<const uint32_t> ph_node_ids,
                                     std::span<const int> ph_utf16_offsets,
                                     std::span<const float> ph_widths, std::span<const float> ph_heights,
                                     std::span<const uint8_t> ph_aligns,
                                     const QtTextStyle& style, qreal width, QTextOption::WrapMode wrap_mode,
                                     NvPlaceholderLayout* out_places, uint32_t out_cap,
                                     uint32_t* out_count) {
  QTextDocument doc;
  configure_placeholder_doc(doc, handler, text, formats, style, width, wrap_mode);
  const QSizeF sz(doc.idealWidth(), doc.size().height());
  const QAbstractTextDocumentLayout* dl = doc.documentLayout();
  uint32_t written = 0u;
  const size_t n = std::min({ph_node_ids.size(), ph_utf16_offsets.size(), ph_widths.size(), ph_heights.size(),
                             ph_aligns.size()});
  for (size_t i = 0u; i < n && written < out_cap && out_places != nullptr; ++i) {
    const int pos = ph_utf16_offsets[i];
    const QTextBlock blk = doc.findBlock(pos);
    if (!blk.isValid() || blk.layout() == nullptr) continue;
    const int rel = pos - blk.position();
    const QTextLine line = blk.layout()->lineForTextPosition(rel);
    if (!line.isValid()) continue;
    const QPointF blk_tl = dl != nullptr ? dl->blockBoundingRect(blk).topLeft() : QPointF{};
    const qreal x0 = line.cursorToX(rel, QTextLine::Leading);
    const qreal x1 = line.cursorToX(rel, QTextLine::Trailing);
    const float pw = ph_widths[i];
    const float ph = ph_heights[i];
    const qreal line_top = blk_tl.y() + line.y();
    qreal top_y = line_top + line.ascent() - static_cast<qreal>(ph);
    switch (ph_aligns[i]) {
      case 1u: case 5u: case 6u: top_y = line_top; break;
      case 3u: case 4u: case 7u: top_y = line_top + line.height() - static_cast<qreal>(ph); break;
      case 2u: top_y = line_top + (line.height() - static_cast<qreal>(ph)) * 0.5; break;
      default: break;
    }
    out_places[written++] = NvPlaceholderLayout{
        ph_node_ids[i],
        static_cast<float>(blk_tl.x() + std::min(x0, x1)),
        static_cast<float>(top_y),
        pw,
        ph,
    };
  }
  if (out_count != nullptr) *out_count = written;
  return sz;
}

inline int hit_test_placeholder_doc(QObject* handler, const QString& text,
                                    const QList<QTextLayout::FormatRange>& formats, const QtTextStyle& style,
                                    qreal width, QTextOption::WrapMode wrap_mode, float x, float y) {
  QTextDocument doc;
  configure_placeholder_doc(doc, handler, text, formats, style, width, wrap_mode);
  return doc.documentLayout() != nullptr
             ? doc.documentLayout()->hitTest(QPointF(static_cast<qreal>(x), static_cast<qreal>(y)), Qt::ExactHit)
             : -1;
}

inline const NvTextRun& first_text_run(const NvTextParagraphView& para, const NvTextRun& fallback) noexcept {
  if (para.run_count == 0u || para.runs == nullptr) return fallback;
  for (uint32_t i = 0u; i < para.run_count; ++i) {
    if ((para.runs[i].run_flags & host::kTextRunFlagPlaceholder) == 0u) return para.runs[i];
  }
  return fallback;
}

inline QTextCharFormat make_placeholder_char_format(const NvTextRun& run) {
  QTextCharFormat f;
  f.setObjectType(kPlaceholderObjectType);
  f.setProperty(kPlaceholderWidthProp, static_cast<double>(std::isfinite(run.font_size) && run.font_size > 0.0f ? run.font_size : 0.0f));
  f.setProperty(kPlaceholderHeightProp, static_cast<double>(std::isfinite(run.line_height) && run.line_height > 0.0f ? run.line_height : 0.0f));
  f.setProperty(kPlaceholderAlignProp, static_cast<int>(run.line_height_unit));
  f.setVerticalAlignment(run.line_height_unit == 2u ? QTextCharFormat::AlignMiddle
                         : (run.line_height_unit == 1u || run.line_height_unit == 5u || run.line_height_unit == 6u) ? QTextCharFormat::AlignTop
                         : (run.line_height_unit == 3u || run.line_height_unit == 4u || run.line_height_unit == 7u) ? QTextCharFormat::AlignBottom
                                                                                                                    : QTextCharFormat::AlignBaseline);
  return f;
}

inline QTextOption::WrapMode qt_wrap_mode(host::TextWrap wrap) noexcept {
  switch (wrap) {
    case host::TextWrap::None: return QTextOption::NoWrap;
    case host::TextWrap::Word: return QTextOption::WordWrap;
    case host::TextWrap::BreakWord:
    case host::TextWrap::Anywhere: return QTextOption::WrapAtWordBoundaryOrAnywhere;
    case host::TextWrap::BreakAll: return QTextOption::WrapAnywhere;
  }
  return QTextOption::WordWrap;
}

struct QtRunRange { int start; int end; uint32_t node_id; float pw; float ph; uint8_t align; bool hidden; bool is_ph; };

template <typename CharFormatFn>
inline void build_paragraph_ranges(const NvTextParagraphView& para, QString& full,
                                   QList<QTextLayout::FormatRange>& formats,
                                   std::vector<QtRunRange>& ranges, CharFormatFn&& make_cf) {
  ranges.reserve(para.run_count);
  formats.reserve(static_cast<qsizetype>(para.run_count));
  for (uint32_t i = 0u; i < para.run_count; ++i) {
    const NvTextRun& run = para.runs[i];
    const bool is_ph = (run.run_flags & host::kTextRunFlagPlaceholder) != 0u;
    const QString piece = is_ph ? QString(QChar::ObjectReplacementCharacter) : display_text(host::run_text_view(para, run));
    if (piece.isEmpty()) continue;
    const int start = static_cast<int>(full.size()), len = static_cast<int>(piece.size());
    QTextLayout::FormatRange fr;
    fr.start = start; fr.length = len; fr.format = make_cf(para, run);
    formats.push_back(std::move(fr));
    const float pw = is_ph && std::isfinite(run.font_size) && run.font_size > 0.0f ? run.font_size : 0.0f;
    const float ph = is_ph && std::isfinite(run.line_height) && run.line_height > 0.0f ? run.line_height : 0.0f;
    ranges.push_back(QtRunRange{start, start + len, run.node_id, pw, ph, run.line_height_unit,
                                (run.run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u, is_ph});
    full.append(piece);
  }
}

}  // namespace nv::qt::detail
