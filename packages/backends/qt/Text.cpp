#include <nv/qt/text.hpp>

#include <nv/qt/paint.hpp>

#include <nv/host/font_family.hpp>
#include <nv/host/runtime_session.hpp>

#include <QFontInfo>
#include <QFontMetricsF>
#include <QGuiApplication>
#include <QList>
#include <QStringList>
#include <QTextCharFormat>
#include <QTextOption>

#include <algorithm>
#include <cmath>
#include <iterator>
#include <limits>
#include <utility>

namespace nv::qt {

namespace {

constexpr qreal kUnbounded = 1.0e7;

[[nodiscard]] float font_px(float size) noexcept { return std::isfinite(size) && size > 0.0f ? size : 16.0f; }

/// The installed family a CSS generic (`monospace`, `serif`, ...) resolves to through Qt's style
/// hints, or empty for a named family. `setFamilies` does not resolve generics (nor the alias
/// `QFontDatabase::systemFont` may report); resolved once per generic on the GUI thread.
[[nodiscard]] QString generic_family(host::GenericFamily generic) {
  struct Generic {
    std::string_view css;
    QFont::StyleHint hint;
  };
  // Indexed by `host::GenericFamily`.
  static constexpr Generic kGenerics[] = {
      {"", QFont::AnyStyle},          {"serif", QFont::Serif},     {"sans-serif", QFont::SansSerif},
      {"monospace", QFont::Monospace}, {"cursive", QFont::Cursive}, {"fantasy", QFont::Fantasy},
      {"system-ui", QFont::System},
  };
  static_assert(std::size(kGenerics) == static_cast<size_t>(host::GenericFamily::SystemUi) + 1u);
  static QString resolved[std::size(kGenerics)];
  const auto i = static_cast<size_t>(generic);
  if (generic == host::GenericFamily::None || i >= std::size(kGenerics)) return {};
  if (resolved[i].isEmpty()) {
    QFont probe(QString::fromLatin1(kGenerics[i].css.data(), static_cast<qsizetype>(kGenerics[i].css.size())));
    probe.setStyleHint(kGenerics[i].hint);
    resolved[i] = QFontInfo(probe).family();
  }
  return resolved[i];
}

/// Wrapping, line clamp and absolute line box shared by the painted and measured styles.
[[nodiscard]] QtTextStyle paragraph(float font_size, host::TextWrap wrap, uint32_t max_lines,
                                    uint32_t line_height_unit, float line_height) {
  QtTextStyle out;
  out.wrap = wrap;
  out.max_lines = static_cast<int>(std::min<uint32_t>(max_lines, static_cast<uint32_t>(std::numeric_limits<int>::max())));
  out.line_height = static_cast<qreal>(host::line_height_points(line_height_unit, line_height, font_px(font_size)));
  return out;
}

Qt::Alignment alignment(uint8_t text_align) noexcept {
  switch (text_align) {
    case NV_TEXT_ALIGN_CENTER: return Qt::AlignHCenter;
    case NV_TEXT_ALIGN_END:
    case NV_TEXT_ALIGN_RIGHT: return Qt::AlignRight;
    default: return Qt::AlignLeft;
  }
}

}  // namespace

QFont make_font(float size, uint16_t weight, uint8_t font_style, std::string_view family, float letter_spacing,
                uint8_t decoration, std::span<const host::FontSetting> variations,
                std::span<const host::FontSetting> features,
                uint8_t decoration_style = NV_TEXT_DECORATION_STYLE_SOLID) {
  QFont font = QGuiApplication::instance() != nullptr ? QGuiApplication::font() : QFont();
  font.setPixelSize(std::max(1, static_cast<int>(std::lround(std::min(font_px(size), 1.0e6f)))));
  font.setWeight(static_cast<QFont::Weight>(std::clamp<int>(weight, 1, 1000)));
  font.setStyle(font_style == NV_FONT_STYLE_ITALIC    ? QFont::StyleItalic
                : font_style == NV_FONT_STYLE_OBLIQUE ? QFont::StyleOblique
                                                       : QFont::StyleNormal);
  QStringList families;
  host::for_each_font_family(family, [&](std::string_view name, bool quoted) {
    // A quoted "serif" is a family name; unquoted generics match ASCII case-insensitively.
    QString family = quoted ? QString() : generic_family(host::generic_font_family(name));
    families.push_back(!family.isEmpty() ? std::move(family)
                                         : QString::fromUtf8(name.data(), static_cast<qsizetype>(name.size())));
    return true;
  });
  if (!families.isEmpty()) font.setFamilies(families);
  if (std::isfinite(letter_spacing) && letter_spacing != 0.0f) {
    font.setLetterSpacing(QFont::AbsoluteSpacing, static_cast<qreal>(letter_spacing));
  }
  const bool solid = decoration_style == NV_TEXT_DECORATION_STYLE_SOLID;
  font.setUnderline((decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u);
  font.setOverline(solid && (decoration & NV_TEXT_DECORATION_OVERLINE) != 0u);
  font.setStrikeOut(solid && (decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u);
#if QT_VERSION >= QT_VERSION_CHECK(6, 7, 0)
  font.clearVariableAxes();
  for (const host::FontSetting& axis : variations) {
    if (const auto tag = QFont::Tag::fromValue(axis.tag_be_u32)) font.setVariableAxis(*tag, axis.value);
  }
  font.clearFeatures();
  for (const host::FontSetting& feature : features) {
    if (const auto tag = QFont::Tag::fromValue(feature.tag_be_u32)) {
      font.setFeature(*tag, static_cast<quint32>(std::max(0.0f, feature.value)));
    }
  }
#else
  (void)variations;
  (void)features;
#endif
  return font;
}

static QTextCharFormat::UnderlineStyle qt_underline_style(uint8_t style) noexcept {
  switch (style) {
    case NV_TEXT_DECORATION_STYLE_DOTTED: return QTextCharFormat::DotLine;
    case NV_TEXT_DECORATION_STYLE_DASHED: return QTextCharFormat::DashUnderline;
    case NV_TEXT_DECORATION_STYLE_WAVY: return QTextCharFormat::WaveUnderline;
    default: return QTextCharFormat::SingleUnderline;
  }
}

constexpr int kDecoProp = QTextFormat::UserProperty + 1;

/// The character format of one compiled run: its font (family, size, weight, style, spacing,
/// decoration, axes, features) and core's superscript / subscript baseline shift.
static QTextCharFormat run_char_format(const NvTextParagraphView& para, const NvTextRun& run) {
  QTextCharFormat f;
  f.setFont(make_font(run.font_size, run.font_weight, run.font_style, host::run_font_family_view(para, run),
                      run.letter_spacing, run.text_decoration, host::run_variations(para, run),
                      host::run_features(para, run), run.text_decoration_style));
  if ((run.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
    f.setUnderlineStyle(qt_underline_style(run.text_decoration_style));
  }
  if (run.text_decoration != 0u && run.text_decoration_style != NV_TEXT_DECORATION_STYLE_SOLID) {
    f.setProperty(kDecoProp, static_cast<int>((static_cast<uint32_t>(run.text_decoration) << 8u) |
                                              static_cast<uint32_t>(run.text_decoration_style)));
  }
  if (run.baseline_shift != 0.0f && std::isfinite(run.baseline_shift) && run.font_size > 0.0f) {
    // Percent of the run's font size, positive up (`QTextCharFormat::setBaselineOffset`).
    f.setBaselineOffset(static_cast<qreal>(run.baseline_shift) / static_cast<qreal>(run.font_size) * 100.0);
  }
  return f;
}

QtTextStyle text_style(const host::TextStyle& s, std::span<const host::FontSetting> variations,
                       std::span<const host::FontSetting> features) {
  QtTextStyle out = paragraph(s.font_size, s.wrap(), s.max_lines, static_cast<uint32_t>(s.line_height.unit),
                              s.line_height.value);
  out.font = make_font(s.font_size, s.font_weight, s.font_style, s.font_family, s.letter_spacing, s.text_decoration,
                       variations, features, s.text_decoration_style);
  out.color = qcolor(s.color);
  out.align = alignment(s.text_align);
  out.justify = s.text_align == NV_TEXT_ALIGN_JUSTIFY;
  out.text_decoration = s.text_decoration;
  out.text_decoration_style = s.text_decoration_style;
  return out;
}

QtTextStyle text_style(const NvTextParagraphView& para, const NvTextRun& run) {
  QtTextStyle out = paragraph(run.font_size, host::text_wrap(para.white_space, para.word_break, para.overflow_wrap),
                              para.max_lines, run.line_height_unit, run.line_height);
  out.font = run_char_format(para, run).font();
  out.align = alignment(para.text_align);
  out.justify = para.text_align == NV_TEXT_ALIGN_JUSTIFY;
  out.text_decoration = run.text_decoration;
  out.text_decoration_style = run.text_decoration_style;
  return out;
}

QString scene_string(std::string_view utf8, bool keep_newlines) {
  QString text = QString::fromUtf8(utf8.data(), static_cast<qsizetype>(utf8.size()));
  text.replace(QStringLiteral("\r\n"), QStringLiteral("\n"));
  qsizetype out = 0;
  for (const QChar c : std::as_const(text)) {
    const char16_t u = c.unicode();
    if (u == u'\n') {
      if (keep_newlines) text[out++] = c;
      else text[out++] = QChar(u' ');
    } else if (u == u'\t') {
      text[out++] = QChar(u' ');
    } else if (u >= 0x20u && !(u >= 0x7Fu && u <= 0x9Fu)) {
      text[out++] = c;
    }
  }
  text.truncate(out);
  return text;
}

QString display_text(std::string_view utf8) {
  QString text = scene_string(utf8, true);
  text.replace(QChar(u'\n'), QChar::LineSeparator);
  return text;
}

namespace {

[[nodiscard]] bool bounded_width(qreal width) noexcept { return std::isfinite(width) && width >= 0.0; }

/// `QTextOption` wrap mode of a resolved `TextWrap` (`Word`: an over-long word overflows, so
/// min-content is the longest word).
[[nodiscard]] QTextOption::WrapMode qt_wrap(host::TextWrap wrap) noexcept {
  switch (wrap) {
    case host::TextWrap::None: return QTextOption::NoWrap;
    case host::TextWrap::Word: return QTextOption::WordWrap;
    case host::TextWrap::BreakWord:
    case host::TextWrap::Anywhere: return QTextOption::WrapAtWordBoundaryOrAnywhere;
    case host::TextWrap::BreakAll: return QTextOption::WrapAnywhere;
  }
  return QTextOption::WordWrap;
}

struct LaidOut {
  QSizeF size;
  int visible = 0;
  bool truncated = false;
};

/// Lays `layout` (holding the text) out at `width` with `style`.
LaidOut lay_out(QTextLayout& layout, const QtTextStyle& style, qreal width) {
  const bool bounded = bounded_width(width);
  layout.setFont(style.font);
  QTextOption option;
  option.setWrapMode(bounded ? qt_wrap(style.wrap) : QTextOption::NoWrap);
  option.setAlignment(style.justify ? Qt::AlignJustify : style.align);
  layout.setTextOption(option);

  LaidOut out;
  qreal y = 0.0;
  qreal widest = 0.0;
  layout.beginLayout();
  for (QTextLine line = layout.createLine(); line.isValid(); line = layout.createLine()) {
    line.setLineWidth(bounded ? width : kUnbounded);
    if (style.max_lines > 0 && out.visible == style.max_lines) {
      out.truncated = true;
      break;
    }
    const qreal natural = line.height();
    const qreal box = style.line_height > 0.0 ? style.line_height : natural;
    line.setPosition(QPointF(0.0, y + (box - natural) * 0.5));  // CSS half-leading
    widest = std::max(widest, line.naturalTextWidth());
    y += box;
    ++out.visible;
  }
  layout.endLayout();
  out.size = QSizeF(widest, y);
  return out;
}

void stroke_qt_rule(QPainter& p, qreal x0, qreal x1, qreal y, uint8_t style, const QColor& col, qreal thick) {
  if (x1 <= x0) return;
  QPen pen(col, thick);
  if (style == NV_TEXT_DECORATION_STYLE_DOUBLE) {
    const qreal off = std::max<qreal>(1.5, thick * 1.4) * 0.5;
    p.setPen(pen);
    p.drawLine(QPointF(x0, y - off), QPointF(x1, y - off));
    p.drawLine(QPointF(x0, y + off), QPointF(x1, y + off));
    return;
  }
  if (style == NV_TEXT_DECORATION_STYLE_DOTTED) {
    pen.setStyle(Qt::DotLine);
    p.setPen(pen);
    p.drawLine(QPointF(x0, y), QPointF(x1, y));
    return;
  }
  if (style == NV_TEXT_DECORATION_STYLE_DASHED) {
    pen.setStyle(Qt::DashLine);
    p.setPen(pen);
    p.drawLine(QPointF(x0, y), QPointF(x1, y));
    return;
  }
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

void draw_extra_deco_span(QPainter& p, qreal x0, qreal x1, qreal baseline, qreal ascent, const QFont& font,
                          const QColor& col, uint8_t deco, uint8_t dstyle) {
  if (x1 <= x0 || deco == 0u || dstyle == NV_TEXT_DECORATION_STYLE_SOLID) return;
  const QFontMetricsF fm(font);
  const qreal thick = std::max<qreal>(1.0, fm.lineWidth());
  if (dstyle == NV_TEXT_DECORATION_STYLE_DOUBLE && (deco & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
    const qreal y2 = baseline + fm.underlinePos() + std::max<qreal>(2.0, thick * 2.0);
    p.setPen(QPen(col, thick));
    p.drawLine(QPointF(x0, y2), QPointF(x1, y2));
  }
  if ((deco & NV_TEXT_DECORATION_OVERLINE) != 0u) {
    stroke_qt_rule(p, x0, x1, baseline - ascent + thick * 0.5, dstyle, col, thick);
  }
  if ((deco & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) {
    stroke_qt_rule(p, x0, x1, baseline - fm.strikeOutPos(), dstyle, col, thick);
  }
}

/// Paints laid-out `layout` (of `text`) with its top-left at `origin`.
void draw_laid_out(const QTextLayout& layout, const LaidOut& laid, const QString& text, const QtTextStyle& style,
                   qreal width, QPainter& p, QPointF origin) {
  p.save();
  p.setFont(style.font);
  p.setPen(style.color);
  const QList<QTextLayout::FormatRange> formats = layout.formats();
  const bool has_multi_runs = !formats.isEmpty() && formats.size() > 1;
  const int plain = laid.truncated ? laid.visible - 1 : laid.visible;
  for (int i = 0; i < plain; ++i) {
    const QTextLine line = layout.lineAt(i);
    line.draw(&p, origin);
    const qreal baseline = origin.y() + line.y() + line.ascent();
    if (!has_multi_runs) {
      const QRectF nr = line.naturalTextRect();
      draw_extra_deco_span(p, origin.x() + nr.left(), origin.x() + nr.right(), baseline, line.ascent(),
                           style.font, style.color, style.text_decoration, style.text_decoration_style);
    } else {
      const int ls = line.textStart(), le = ls + line.textLength();
      for (const auto& fr : formats) {
        if (!fr.format.hasProperty(kDecoProp)) continue;
        const int s = std::max(ls, fr.start), e = std::min(le, fr.start + fr.length);
        if (e <= s) continue;
        const uint32_t packed = static_cast<uint32_t>(fr.format.intProperty(kDecoProp));
        const qreal x0 = origin.x() + line.cursorToX(s);
        const qreal x1 = origin.x() + line.cursorToX(e);
        const QColor col = fr.format.hasProperty(QTextFormat::ForegroundBrush) ? fr.format.foreground().color() : style.color;
        draw_extra_deco_span(p, std::min(x0, x1), std::max(x0, x1), baseline, line.ascent(),
                             fr.format.font(), col, static_cast<uint8_t>((packed >> 8u) & 0xFFu),
                             static_cast<uint8_t>(packed & 0xFFu));
      }
    }
  }
  if (laid.truncated && laid.visible > 0) {
    // The last visible line carries the ellipsis for everything after it.
    const QTextLine last = layout.lineAt(laid.visible - 1);
    QString rest = text.mid(last.textStart());
    rest.replace(QChar::LineSeparator, QChar(' '));
    const QFontMetricsF fm(style.font);
    const qreal avail = bounded_width(width) ? width : last.naturalTextWidth();
    const QString elided = fm.elidedText(rest, Qt::ElideRight, avail);
    const qreal advance = fm.horizontalAdvance(elided);
    const qreal dx = (style.align & Qt::AlignHCenter) ? (avail - advance) * 0.5
                     : (style.align & Qt::AlignRight) ? avail - advance
                                                      : 0.0;
    const qreal baseline = origin.y() + last.y() + last.ascent();
    p.setPen(style.color);
    p.drawText(QPointF(origin.x() + dx, baseline), elided);
    draw_extra_deco_span(p, origin.x() + dx, origin.x() + dx + advance, baseline, last.ascent(),
                         style.font, style.color, style.text_decoration, style.text_decoration_style);
  }
  p.restore();
}

}  // namespace

QSizeF layout_text(const QString& text, const QtTextStyle& style, qreal width, QPainter* painter, QPointF origin) {
  if (text.isEmpty()) return QSizeF(0.0, 0.0);
  QTextLayout layout(text);
  const LaidOut laid = lay_out(layout, style, width);
  if (painter != nullptr) draw_laid_out(layout, laid, text, style, width, *painter, origin);
  return laid.size;
}

bool formats_equal(const QList<QTextLayout::FormatRange>& a, const QList<QTextLayout::FormatRange>& b) noexcept {
  if (a.size() != b.size()) return false;
  for (qsizetype i = 0; i < a.size(); ++i) {
    if (a[i].start != b[i].start || a[i].length != b[i].length || !(a[i].format == b[i].format)) return false;
  }
  return true;
}

void build_paragraph_formats(const NvTextParagraphView& para, bool for_paint, QString& out_text,
                             QList<QTextLayout::FormatRange>& out_formats) {
  out_text.clear();
  out_formats.clear();
  if (para.runs == nullptr || para.run_count == 0u) {
    out_text = display_text(host::str_view(para.text));
    return;
  }
  out_formats.reserve(static_cast<qsizetype>(para.run_count));
  for (uint32_t i = 0u; i < para.run_count; ++i) {
    const NvTextRun& run = para.runs[i];
    const QString piece = display_text(host::run_text_view(para, run));
    if (piece.isEmpty()) continue;
    QTextLayout::FormatRange fr;
    fr.start = static_cast<int>(out_text.size());
    fr.length = static_cast<int>(piece.size());
    fr.format = run_char_format(para, run);
    if (for_paint) {
      const bool hidden = (run.run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u;
      fr.format.setForeground(QBrush(hidden ? QColor(Qt::transparent) : qcolor(run.color)));
      if (!hidden && (run.background >> 24u) != 0u) {
        fr.format.setBackground(QBrush(qcolor(run.background)));
      }
    }
    out_formats.push_back(std::move(fr));
    out_text.append(piece);
  }
}

QSizeF TextLayoutCache::paint(const QString& text, const QtTextStyle& style, qreal width, QPainter* painter,
                              QPointF origin, const QList<QTextLayout::FormatRange>& formats) {
  if (text.isEmpty()) return QSizeF(0.0, 0.0);
  if (!layout_ || text != text_ || !(style == style_) || width != width_ || !formats_equal(formats, formats_)) {
    text_ = text;
    style_ = style;
    formats_ = formats;
    width_ = width;
    layout_.emplace(text);
    if (!formats_.isEmpty()) {
      layout_->setFormats(formats_);
    } else if ((style.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u &&
               style.text_decoration_style != NV_TEXT_DECORATION_STYLE_SOLID &&
               style.text_decoration_style != NV_TEXT_DECORATION_STYLE_DOUBLE) {
      QTextLayout::FormatRange fr;
      fr.start = 0;
      fr.length = static_cast<int>(text.size());
      fr.format.setFont(style.font);
      fr.format.setUnderlineStyle(qt_underline_style(style.text_decoration_style));
      layout_->setFormats({fr});
    }
    const LaidOut laid = lay_out(*layout_, style, width);
    size_ = laid.size;
    visible_ = laid.visible;
    truncated_ = laid.truncated;
  }
  if (painter != nullptr) {
    draw_laid_out(*layout_, LaidOut{size_, visible_, truncated_}, text_, style_, width_, *painter, origin);
  }
  return size_;
}

NvIntrinsicSize measure_paragraph(const NvTextParagraphView& para, float max_width) {
  const std::string_view text = host::str_view(para.text);
  if (text.empty()) return NvIntrinsicSize{0.0f, 0.0f};
  const NvTextRun fallback = host::make_text_run(0u, static_cast<uint32_t>(text.size()), 16.0f, 400u);
  const NvTextRun& first = (para.run_count > 0u && para.runs != nullptr) ? para.runs[0] : fallback;
  QtTextStyle resolved = text_style(para, first);
  if (max_width == 0.0f) resolved.wrap = host::min_content_wrap(resolved.wrap);
  if (para.run_count <= 1u || para.runs == nullptr) {
    const QSizeF size = layout_text(display_text(text), resolved, max_width);
    return NvIntrinsicSize{static_cast<float>(std::ceil(size.width())), static_cast<float>(std::ceil(size.height()))};
  }
  QString full;
  QList<QTextLayout::FormatRange> formats;
  build_paragraph_formats(para, false, full, formats);
  if (full.isEmpty()) return NvIntrinsicSize{0.0f, 0.0f};
  QTextLayout layout(full);
  layout.setFormats(formats);
  const LaidOut laid = lay_out(layout, resolved, max_width);
  return NvIntrinsicSize{static_cast<float>(std::ceil(laid.size.width())),
                          static_cast<float>(std::ceil(laid.size.height()))};
}

uint32_t hit_test_paragraph(const NvTextParagraphView& para, float box_width, float x, float y) {
  if (para.text.ptr == nullptr || para.text.len == 0u || para.runs == nullptr || para.run_count == 0u ||
      !std::isfinite(x) || !std::isfinite(y) || x < 0.0f || y < 0.0f) {
    return 0u;
  }
  struct RunRange {
    int start;
    int end;
    uint32_t node_id;
    bool hidden;
  };
  QString full;
  QList<QTextLayout::FormatRange> formats;
  std::vector<RunRange> ranges;
  ranges.reserve(para.run_count);
  formats.reserve(static_cast<qsizetype>(para.run_count));
  for (uint32_t i = 0u; i < para.run_count; ++i) {
    const NvTextRun& run = para.runs[i];
    const QString piece = display_text(host::run_text_view(para, run));
    if (piece.isEmpty()) continue;
    const int start = static_cast<int>(full.size());
    const int len = static_cast<int>(piece.size());
    QTextLayout::FormatRange fr;
    fr.start = start;
    fr.length = len;
    fr.format = run_char_format(para, run);
    formats.push_back(std::move(fr));
    ranges.push_back(RunRange{start, start + len, run.node_id, (run.run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u});
    full.append(piece);
  }
  if (full.isEmpty() || ranges.empty()) return 0u;
  QtTextStyle resolved = text_style(para, para.runs[0]);
  const qreal width = (resolved.wrap != host::TextWrap::None && std::isfinite(box_width) && box_width > 0.0f)
                          ? static_cast<qreal>(box_width)
                          : std::numeric_limits<qreal>::infinity();
  QTextLayout layout(full);
  layout.setFormats(formats);
  const LaidOut laid = lay_out(layout, resolved, width);
  for (int i = 0; i < laid.visible; ++i) {
    const QTextLine line = layout.lineAt(i);
    const QRectF nr = line.naturalTextRect();
    if (static_cast<qreal>(y) < nr.top() || static_cast<qreal>(y) > nr.bottom()) continue;
    if (static_cast<qreal>(x) < nr.left() || static_cast<qreal>(x) >= nr.right()) return 0u;
    const int cursor = line.xToCursor(static_cast<qreal>(x), QTextLine::CursorOnCharacter);
    if (cursor < line.textStart() || cursor >= line.textStart() + line.textLength()) return 0u;
    for (const RunRange& r : ranges) {
      if (cursor >= r.start && cursor < r.end) return r.hidden ? 0u : r.node_id;
    }
    return 0u;
  }
  return 0u;
}

}  // namespace nv::qt
