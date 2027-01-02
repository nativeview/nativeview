#include <nv/qt/text.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/placeholder.hpp>

#include <nv/host/font_family.hpp>
#include <nv/host/runtime_session.hpp>

#include <QFontInfo>
#include <QFontMetricsF>
#include <QGuiApplication>
#include <QList>
#include <QStringList>
#include <QTextCharFormat>
#include <QTextObjectInterface>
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

using detail::kBaselineShiftProp; using detail::kDecoProp;
using detail::kPlaceholderAlignProp; using detail::kPlaceholderHeightProp;
using detail::kPlaceholderObjectType; using detail::kPlaceholderWidthProp;

class NvPlaceholderTextObject final : public QObject, public QTextObjectInterface {
  Q_OBJECT
  Q_INTERFACES(QTextObjectInterface)
 public:
  QSizeF intrinsicSize(QTextDocument*, int, const QTextFormat& fmt) override {
    return QSizeF(std::max<qreal>(0.0, fmt.doubleProperty(kPlaceholderWidthProp)),
                  std::max<qreal>(0.0, fmt.doubleProperty(kPlaceholderHeightProp)));
  }
  void drawObject(QPainter*, const QRectF&, QTextDocument*, int, const QTextFormat&) override {}
};

static NvPlaceholderTextObject& placeholder_handler() {
  thread_local NvPlaceholderTextObject handler;
  return handler;
}

/// The character format of one compiled run: font (family, size, weight, style, spacing,
/// decoration, axes, features), paint-only baseline shift, or inline widget placeholder box.
static QTextCharFormat run_char_format(const NvTextParagraphView& para, const NvTextRun& run) {
  if ((run.run_flags & host::kTextRunFlagPlaceholder) != 0u) return detail::make_placeholder_char_format(run);
  QTextCharFormat f;
  const bool hidden = (run.run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u;
  const host::TextLines lines = hidden ? host::TextLines{} : host::TextLines::of(run);
  const uint8_t qt_lines = (hidden || lines.own()) ? uint8_t{0} : run.text_decoration;
  f.setFont(make_font(run.font_size, run.font_weight, run.font_style, host::run_font_family_view(para, run),
                      run.letter_spacing, qt_lines, host::run_variations(para, run),
                      host::run_features(para, run), run.text_decoration_style));
  if (lines.own()) detail::set_own_lines(f, lines);
  if ((qt_lines & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
    f.setUnderlineStyle(qt_underline_style(run.text_decoration_style));
  }
  if (!hidden && (lines.own() || (run.text_decoration != 0u && run.text_decoration_style != NV_TEXT_DECORATION_STYLE_SOLID))) {
    f.setProperty(kDecoProp, static_cast<int>((static_cast<uint32_t>(run.text_decoration) << 8u) |
                                              static_cast<uint32_t>(run.text_decoration_style)));
  }
  // Paint-only baseline shift: stored in custom property instead of `setBaselineOffset` so
  // raised superscripts keep the unshifted line box height.
  if (run.baseline_shift != 0.0f && std::isfinite(run.baseline_shift)) {
    f.setProperty(kBaselineShiftProp, static_cast<double>(run.baseline_shift));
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
[[nodiscard]] QTextOption::WrapMode qt_wrap(host::TextWrap wrap) noexcept { return detail::qt_wrap_mode(wrap); }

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

using detail::draw_extra_deco_span;

/// Paints laid-out `layout` (of `text`) with its top-left at `origin`, rendering highlight spans
/// behind glyphs and touch drag handles above glyphs using shared `host::compute_selection_handles`.
void draw_laid_out(const QTextLayout& layout, const LaidOut& laid, const QString& text, const QtTextStyle& style,
                   qreal width, QPainter& p, QPointF origin,
                   std::span<const host::TextHighlightSpan> highlights = {}, bool dark_scheme = false,
                   std::string_view utf8_source = {}, host::SelectionHandles* out_sel_handles = nullptr) {
  if (out_sel_handles != nullptr) *out_sel_handles = host::SelectionHandles{};
  p.save();
  p.setFont(style.font);
  p.setPen(style.color);
  thread_local std::vector<std::pair<host::SelectionHandleGeom, QColor>> handles;
  handles.clear();
  if (!highlights.empty() && laid.visible > 0) {
    const std::string fallback_utf8 = utf8_source.empty() ? text.toUtf8().toStdString() : std::string{};
    const std::string_view utf8 = utf8_source.empty() ? std::string_view(fallback_utf8) : utf8_source;
    const int text_len = static_cast<int>(text.size());
    constexpr uint8_t kPasses[3] = {host::kTextHighlightKindFindPassive, host::kTextHighlightKindFindActive,
                                    host::kTextHighlightKindSelection};
    thread_local std::vector<host::HighlightRect> rects;
    for (const uint8_t pass : kPasses) {
      for (const host::TextHighlightSpan& hl : highlights) {
        if (hl.kind != pass || hl.start_byte >= hl.end_byte) continue;
        const int u16_s = std::clamp<int>(static_cast<int>(host::utf8_byte_to_utf16_index(utf8, hl.start_byte)), 0, text_len);
        const int u16_e = std::clamp<int>(static_cast<int>(host::utf8_byte_to_utf16_index(utf8, hl.end_byte)), 0, text_len);
        if (u16_s >= u16_e) continue;
        rects.clear();
        const bool dark = dark_scheme || hl.is_dark();
        const QColor fill = qcolor(host::resolve_highlight_color(hl.kind, hl.color, dark));
        bool got_start = false, got_end = false, start_rtl = false, end_rtl = false;
        float start_x = 0.0f, start_top = 0.0f, start_bottom = 0.0f;
        float end_x = 0.0f, end_top = 0.0f, end_bottom = 0.0f;
        for (int i = 0; i < laid.visible; ++i) {
          const QTextLine line = layout.lineAt(i);
          const int ls = line.textStart();
          const int le = ls + line.textLength();
          if (le < u16_s) continue;
          if (ls >= u16_e) break;
          const qreal ly = line.y();
          const qreal lh = line.height();
          if (ls == le) {
            const float w = static_cast<float>(std::max<qreal>(1.0, lh * 0.25));
            rects.push_back(host::HighlightRect{0.0f, static_cast<float>(ly), w, static_cast<float>(lh)});
            continue;
          }
          const int s = std::max(ls, u16_s);
          const int e = std::min(le, u16_e);
          if (s >= e) continue;
          const qreal x0 = line.cursorToX(s);
          const qreal x1 = line.cursorToX(e);
          const bool rtl = x1 < x0;
          if (!got_start && u16_s >= ls && u16_s <= le) {
            start_x = static_cast<float>(x0); start_top = static_cast<float>(ly); start_bottom = static_cast<float>(ly + lh);
            start_rtl = rtl; got_start = true;
          }
          if (u16_e >= ls && u16_e <= le) {
            end_x = static_cast<float>(x1); end_top = static_cast<float>(ly); end_bottom = static_cast<float>(ly + lh);
            end_rtl = rtl; got_end = true;
          }
          bool mixed_bidi = false;
          for (int k = s; k < e; ++k) {
            const QChar::Direction d = text.at(k).direction();
            if (d == QChar::DirR || d == QChar::DirAL || d == QChar::DirAN) { mixed_bidi = true; break; }
          }
          if (!mixed_bidi) {
            const qreal left = std::min(x0, x1), w = std::max<qreal>(1.0, std::abs(x1 - x0));
            rects.push_back(host::HighlightRect{static_cast<float>(left), static_cast<float>(ly),
                                                static_cast<float>(w), static_cast<float>(lh)});
          } else {
            const size_t base = rects.size();
            for (int k = s; k < e; ++k) {
              const qreal a = line.cursorToX(k), b = line.cursorToX(k + 1);
              const float l = static_cast<float>(std::min(a, b)), w = static_cast<float>(std::abs(b - a));
              if (w > 0.0f) rects.push_back(host::HighlightRect{l, static_cast<float>(ly), w, static_cast<float>(lh)});
            }
            std::sort(rects.begin() + static_cast<ptrdiff_t>(base), rects.end(),
                      [](const host::HighlightRect& a, const host::HighlightRect& b) { return a.x < b.x; });
            size_t wr = base;
            for (size_t rd = base; rd < rects.size(); ++rd) {
              if (wr > base && rects[rd].x - (rects[wr - 1u].x + rects[wr - 1u].width) < 0.5f) {
                const float rr = std::max(rects[wr - 1u].x + rects[wr - 1u].width, rects[rd].x + rects[rd].width);
                rects[wr - 1u].width = rr - rects[wr - 1u].x;
              } else { rects[wr++] = rects[rd]; }
            }
            rects.resize(wr);
          }
        }
        for (const host::HighlightRect& r : rects) {
          p.fillRect(QRectF(origin.x() + r.x, origin.y() + r.y, r.width, r.height), fill);
        }
        const host::SelectionHandles sh =
            (got_start || got_end)
                ? host::compute_selection_handles_at(start_x, start_top, start_bottom, start_rtl, end_x, end_top,
                                                     end_bottom, end_rtl, hl.show_start_handle() && got_start,
                                                     hl.show_end_handle() && got_end)
                : host::compute_selection_handles(rects, false, false, hl.show_start_handle(), hl.show_end_handle());
        const QColor hcol = qcolor(host::selection_handle_color(dark));
        if (sh.has_start) handles.emplace_back(sh.start, hcol);
        if (sh.has_end) handles.emplace_back(sh.end, hcol);
        if (out_sel_handles != nullptr && hl.kind == host::kTextHighlightKindSelection) {
          if (sh.has_start) { out_sel_handles->has_start = true; out_sel_handles->start = sh.start; }
          if (sh.has_end) { out_sel_handles->has_end = true; out_sel_handles->end = sh.end; }
        }
      }
    }
  }
  const QList<QTextLayout::FormatRange> formats = layout.formats();
  const bool has_own_lines = detail::formats_have_own_lines(formats);
  const bool has_multi_runs = formats.size() > 1 || has_own_lines;
  const bool has_shifts = detail::formats_have_baseline_shift(formats);
  const int plain = laid.truncated ? laid.visible - 1 : laid.visible;
  for (int i = 0; i < plain; ++i) {
    const QTextLine line = layout.lineAt(i);
    if (has_own_lines) detail::draw_own_lines_of(p, line, formats, origin, true);
    if (has_shifts) detail::draw_line_with_shifts(line, formats, style, p, origin);
    else line.draw(&p, origin);
    if (has_own_lines) detail::draw_own_lines_of(p, line, formats, origin, false);
    const qreal baseline = origin.y() + line.y() + line.ascent();
    if (!has_multi_runs) {
      const QRectF nr = line.naturalTextRect();
      draw_extra_deco_span(p, origin.x() + nr.left(), origin.x() + nr.right(), baseline, line.ascent(),
                           style.font, style.color, style.text_decoration, style.text_decoration_style);
    } else if (!has_shifts) {
      const int ls = line.textStart(), le = ls + line.textLength();
      for (const auto& fr : formats) {
        if (!fr.format.hasProperty(kDecoProp) || fr.format.hasProperty(detail::kLineSetProp)) continue;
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
    const auto lined = std::find_if(formats.begin(), formats.end(), [&](const auto& fr) {
      return fr.format.hasProperty(detail::kLineSetProp) && fr.start <= last.textStart() && last.textStart() < fr.start + fr.length;
    });
    if (lined != formats.end()) {
      QFont plain_font = p.font();
      plain_font.setUnderline(false); plain_font.setOverline(false); plain_font.setStrikeOut(false);
      p.setFont(plain_font);
      const auto draw_lines = [&](uint8_t which) {
        host::TextLines t = detail::own_lines(lined->format);
        t.lines &= which;
        detail::draw_own_lines(p, origin.x() + dx, origin.x() + dx + advance, baseline, last.ascent(), t);
      };
      draw_lines(host::kLinesBehindText);
      p.setPen(style.color);
      p.drawText(QPointF(origin.x() + dx, baseline), elided);
      draw_lines(NV_TEXT_DECORATION_LINE_THROUGH);
    } else {
      p.drawText(QPointF(origin.x() + dx, baseline), elided);
      draw_extra_deco_span(p, origin.x() + dx, origin.x() + dx + advance, baseline, last.ascent(),
                           style.font, style.color, style.text_decoration, style.text_decoration_style);
    }
  }
  if (!handles.empty()) {
    p.setClipping(false);
    p.setPen(Qt::NoPen);
    for (const auto& [h, col] : handles) {
      p.setBrush(col);
      p.fillRect(QRectF(origin.x() + h.x - h.stem_width * 0.5, origin.y() + h.top_y, h.stem_width,
                        std::max<qreal>(1.0, h.bottom_y - h.top_y)),
                 col);
      p.drawEllipse(QPointF(origin.x() + h.knob_cx, origin.y() + h.knob_cy), h.knob_radius, h.knob_radius);
    }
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
    const bool is_ph = (run.run_flags & host::kTextRunFlagPlaceholder) != 0u;
    const QString piece = is_ph ? QString(QChar::ObjectReplacementCharacter) : display_text(host::run_text_view(para, run));
    if (piece.isEmpty()) continue;
    QTextLayout::FormatRange fr;
    fr.start = static_cast<int>(out_text.size());
    fr.length = static_cast<int>(piece.size());
    fr.format = run_char_format(para, run);
    if (for_paint && !is_ph) {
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
                              QPointF origin, const QList<QTextLayout::FormatRange>& formats,
                              std::span<const host::TextHighlightSpan> highlights, bool dark_scheme,
                              std::string_view utf8_source) {
  if (text.isEmpty()) return QSizeF(0.0, 0.0);
  if (detail::formats_have_placeholder(formats)) {
    return detail::paint_placeholder_doc(&placeholder_handler(), text, formats, style, width,
                                         bounded_width(width) ? qt_wrap(style.wrap) : QTextOption::NoWrap, painter, origin);
  }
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
    draw_laid_out(*layout_, LaidOut{size_, visible_, truncated_}, text_, style_, width_, *painter, origin, highlights,
                  dark_scheme, utf8_source, &painted_handles_);
  }
  return size_;
}

int TextLayoutCache::hit_test_utf16(QPointF local) const noexcept {
  if (!layout_ || visible_ <= 0) return 0;
  int best = visible_ - 1;
  for (int i = 0; i < visible_; ++i) {
    const QTextLine line = layout_->lineAt(i);
    if (local.y() < line.y() + line.height()) {
      best = i;
      break;
    }
  }
  return layout_->lineAt(best).xToCursor(local.x());
}

NvIntrinsicSize measure_paragraph(const NvTextParagraphView& para, float max_width) {
  const std::string_view text = host::str_view(para.text);
  if (text.empty()) return NvIntrinsicSize{0.0f, 0.0f};
  const NvTextRun fallback = host::make_text_run(0u, static_cast<uint32_t>(text.size()), 16.0f, 400u);
  QtTextStyle resolved = text_style(para, detail::first_text_run(para, fallback));
  if (max_width == 0.0f) resolved.wrap = host::min_content_wrap(resolved.wrap);
  if ((para.flags & host::kParagraphFlagHasPlaceholders) == 0u && (para.run_count <= 1u || para.runs == nullptr)) {
    const QSizeF size = layout_text(display_text(text), resolved, max_width);
    return NvIntrinsicSize{static_cast<float>(std::ceil(size.width())), static_cast<float>(std::ceil(size.height()))};
  }
  QString full;
  QList<QTextLayout::FormatRange> formats;
  build_paragraph_formats(para, false, full, formats);
  if (full.isEmpty()) return NvIntrinsicSize{0.0f, 0.0f};
  if (detail::formats_have_placeholder(formats)) {
    const QSizeF sz = detail::paint_placeholder_doc(
        &placeholder_handler(), full, formats, resolved, max_width,
        bounded_width(max_width) ? qt_wrap(resolved.wrap) : QTextOption::NoWrap, nullptr, QPointF{});
    return NvIntrinsicSize{static_cast<float>(std::ceil(sz.width())), static_cast<float>(std::ceil(sz.height()))};
  }
  QTextLayout layout(full);
  layout.setFormats(formats);
  const LaidOut laid = lay_out(layout, resolved, max_width);
  return NvIntrinsicSize{static_cast<float>(std::ceil(laid.size.width())),
                          static_cast<float>(std::ceil(laid.size.height()))};
}

void layout_paragraph_placeholders(const NvTextParagraphView& para, float max_width,
                                   NvPlaceholderLayout* out_places, uint32_t out_cap,
                                   uint32_t* out_count, float* out_width, float* out_height) {
  if (out_count != nullptr) *out_count = 0u;
  if (out_width != nullptr) *out_width = 0.0f;
  if (out_height != nullptr) *out_height = 0.0f;
  if (para.text.ptr == nullptr || para.text.len == 0u || para.runs == nullptr || para.run_count == 0u) return;
  QString full; QList<QTextLayout::FormatRange> formats; std::vector<detail::QtRunRange> ranges;
  detail::build_paragraph_ranges(para, full, formats, ranges, run_char_format);
  if (full.isEmpty()) return;
  const NvTextRun fallback = host::make_text_run(0u, 0u, 16.0f, 400u);
  QtTextStyle resolved = text_style(para, detail::first_text_run(para, fallback));
  if (max_width == 0.0f) resolved.wrap = host::min_content_wrap(resolved.wrap);
  std::vector<uint32_t> ids; std::vector<int> offs; std::vector<float> ws; std::vector<float> hs; std::vector<uint8_t> aligns;
  for (const detail::QtRunRange& r : ranges) {
    if (!r.is_ph) continue;
    ids.push_back(r.node_id); offs.push_back(r.start); ws.push_back(r.pw); hs.push_back(r.ph); aligns.push_back(r.align);
  }
  const QSizeF sz = detail::layout_placeholder_doc(
      &placeholder_handler(), full, formats, ids, offs, ws, hs, aligns, resolved, max_width,
      bounded_width(max_width) ? qt_wrap(resolved.wrap) : QTextOption::NoWrap, out_places, out_cap, out_count);
  if (out_width != nullptr) *out_width = static_cast<float>(std::ceil(sz.width()));
  if (out_height != nullptr) *out_height = static_cast<float>(std::ceil(sz.height()));
}

uint32_t hit_test_paragraph(const NvTextParagraphView& para, float box_width, float x, float y) {
  if (para.text.ptr == nullptr || para.text.len == 0u || para.runs == nullptr || para.run_count == 0u ||
      !std::isfinite(x) || !std::isfinite(y) || x < 0.0f || y < 0.0f) return 0u;
  QString full; QList<QTextLayout::FormatRange> formats; std::vector<detail::QtRunRange> ranges;
  detail::build_paragraph_ranges(para, full, formats, ranges, run_char_format);
  if (full.isEmpty() || ranges.empty()) return 0u;
  const NvTextRun fallback = host::make_text_run(0u, 0u, 16.0f, 400u);
  QtTextStyle resolved = text_style(para, detail::first_text_run(para, fallback));
  const qreal width = (resolved.wrap != host::TextWrap::None && std::isfinite(box_width) && box_width > 0.0f)
                          ? static_cast<qreal>(box_width) : std::numeric_limits<qreal>::infinity();
  if (detail::formats_have_placeholder(formats)) {
    const int pos = detail::hit_test_placeholder_doc(
        &placeholder_handler(), full, formats, resolved, width,
        bounded_width(width) ? qt_wrap(resolved.wrap) : QTextOption::NoWrap, x, y);
    if (pos < 0) return 0u;
    for (const detail::QtRunRange& r : ranges) if (pos >= r.start && pos < r.end) return r.hidden ? 0u : r.node_id;
    return 0u;
  }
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
    for (const detail::QtRunRange& r : ranges) if (cursor >= r.start && cursor < r.end) return r.hidden ? 0u : r.node_id;
    return 0u;
  }
  return 0u;
}

}  // namespace nv::qt

#include "Text.moc"
