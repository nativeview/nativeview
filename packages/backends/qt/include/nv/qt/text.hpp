// Shared Qt typography for the Widgets and Quick hosts: inherited `nv.typography` as a `QFont`
// plus paragraph style, one `QTextLayout`-based layout used for both painting and the runtime's
// text measurer (so measured and painted text always wrap identically).
#pragma once

#include <nv/host/font_settings.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/text_selection.hpp>

#include <QColor>
#include <QFont>
#include <QList>
#include <QPainter>
#include <QPointF>
#include <QSizeF>
#include <QString>
#include <QTextLayout>

#include <cstdint>
#include <optional>
#include <span>
#include <string_view>

namespace nv::qt {

/// Owned, resolved paragraph style of one text-bearing node.
struct QtTextStyle {
  QFont font;
  QColor color{Qt::black};
  Qt::Alignment align = Qt::AlignLeft;
  bool justify = false;
  host::TextWrap wrap = host::TextWrap::Word;
  int max_lines = 0;         // 0 = unlimited; overflow is elided with "…"
  qreal line_height = 0.0;   // line box height in px, 0 = the font's natural line height
  uint8_t text_decoration = 0u;
  uint8_t text_decoration_style = NV_TEXT_DECORATION_STYLE_SOLID;

  friend bool operator==(const QtTextStyle&, const QtTextStyle&) = default;
};

/// `QFont` of `size` px, CSS `weight` (1..1000), `NV_FONT_STYLE_*`, optional CSS family list
/// (`host::for_each_font_family`; CSS generics resolve through Qt style hints), letter spacing (px) and
/// `NV_TEXT_DECORATION_*` bits, on top of the application font.
/// OpenType `variations` (axes) and `features` apply on Qt 6.7+ (`QFont::setVariableAxis` /
/// `QFont::setFeature`); older Qt ignores them.
[[nodiscard]] QFont make_font(float size, uint16_t weight, uint8_t font_style = NV_FONT_STYLE_NORMAL,
                              std::string_view family = {}, float letter_spacing = 0.0f, uint8_t decoration = 0u,
                              std::span<const host::FontSetting> variations = {},
                              std::span<const host::FontSetting> features = {});

/// Paragraph style of a resolved (inherited) `TextStyle`.
[[nodiscard]] QtTextStyle text_style(const host::TextStyle& s,
                                     std::span<const host::FontSetting> variations = {},
                                     std::span<const host::FontSetting> features = {});

/// Paragraph style for a paragraph view + primary run: the same font and line metrics as the
/// painted `text_style(host::TextStyle)` (colour, alignment and decoration do not change sizes).
[[nodiscard]] QtTextStyle text_style(const NvTextParagraphView& para, const NvTextRun& run);

/// UTF-8 scene text for a Qt setter: C0 / C1 control characters dropped, tabs as spaces, `\r\n` as
/// `\n`, newlines kept (multi-line inputs) or turned into spaces (names, single-line fields).
[[nodiscard]] QString scene_string(std::string_view utf8, bool keep_newlines = false);

/// UTF-8 scene text as layout text (`\n` / `\r\n` become hard line breaks, as the measurer sees them).
[[nodiscard]] QString display_text(std::string_view utf8);

/// Lays `text` out at `width` (non-finite: unbounded, no wrapping; `0` wraps at every opportunity,
/// the min-content probe) and returns its natural size (widest
/// line, total line-box height). With `painter`, also paints it with its top-left at `origin`,
/// aligned within `width`, in `style.color`.
QSizeF layout_text(const QString& text, const QtTextStyle& style, qreal width, QPainter* painter = nullptr,
                   QPointF origin = {});

/// Builds UTF-16 display text and per-run `QTextLayout::FormatRange` list for `para` (`for_paint`:
/// also applies per-run foreground/background colors and `HIDDEN` transparency).
void build_paragraph_formats(const NvTextParagraphView& para, bool for_paint, QString& out_text,
                             QList<QTextLayout::FormatRange>& out_formats);

/// Equality check over two per-run format lists.
[[nodiscard]] bool formats_equal(const QList<QTextLayout::FormatRange>& a,
                                 const QList<QTextLayout::FormatRange>& b) noexcept;

/// `layout_text` keeping the shaped lines: repaints of the same text, style, formats and width
/// (a node's widget repainting) reuse them. Copies start empty.
class TextLayoutCache {
 public:
  TextLayoutCache() = default;
  TextLayoutCache(const TextLayoutCache&) noexcept {}
  TextLayoutCache& operator=(const TextLayoutCache&) noexcept {
    layout_.reset();
    return *this;
  }

  QSizeF paint(const QString& text, const QtTextStyle& style, qreal width, QPainter* painter = nullptr,
               QPointF origin = {}, const QList<QTextLayout::FormatRange>& formats = {},
               std::span<const host::TextHighlightSpan> highlights = {}, bool dark_scheme = false,
               std::string_view utf8_source = {});

  /// Maps a content-local point to the nearest UTF-16 code-unit offset in the cached layout.
  [[nodiscard]] int hit_test_utf16(QPointF local) const noexcept;
  /// Exact content-local selection touch handle geometry recorded during the last paint pass.
  [[nodiscard]] const host::SelectionHandles& painted_handles() const noexcept { return painted_handles_; }

 private:
  QString text_;
  QtTextStyle style_;
  QList<QTextLayout::FormatRange> formats_;
  qreal width_ = 0.0;
  std::optional<QTextLayout> layout_;
  QSizeF size_;
  int visible_ = 0;
  bool truncated_ = false;
  host::SelectionHandles painted_handles_{};
};

/// Runtime paragraph measurer (`NvRuntimeMeasureParagraphFn` semantics): `para` laid out with
/// per-run `QTextLayout::FormatRange` spans wrapped at `max_width` (`INFINITY` = unconstrained);
/// sizes are ceiled to whole px.
[[nodiscard]] NvIntrinsicSize measure_paragraph(const NvTextParagraphView& para, float max_width);

/// Runtime paragraph hit-tester (`NvRuntimeHitTestParagraphFn` semantics): resolves paragraph-local
/// `(x, y)` inside `box_width` to the owning run's `NodeId`, or `0` on miss / trailing whitespace /
/// `HIDDEN` run.
[[nodiscard]] uint32_t hit_test_paragraph(const NvTextParagraphView& para, float box_width, float x, float y);

/// Runtime paragraph placeholder layout (`NvRuntimeLayoutParagraphPlaceholdersFn` semantics).
void layout_paragraph_placeholders(const NvTextParagraphView& para, float max_width,
                                   NvPlaceholderLayout* out_places, uint32_t out_cap,
                                   uint32_t* out_count, float* out_width, float* out_height);

}  // namespace nv::qt
