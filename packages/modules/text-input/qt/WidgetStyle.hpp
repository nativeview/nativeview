// Internal Qt Widgets text-input style helpers: the node's box visual and content insets as a
// `QLineEdit` / `QPlainTextEdit` style sheet.
#pragma once

#include <nv/qt/paint.hpp>

#include <QColor>
#include <QString>

#include <algorithm>

namespace nv::text_input_qt {

inline qreal css_px(qreal v) noexcept { return std::max(0.0, v); }

inline QString css_color(const QColor& c) {
  return QStringLiteral("rgba(%1, %2, %3, %4)").arg(c.red()).arg(c.green()).arg(c.blue()).arg(c.alpha());
}

inline QString input_style_sheet(const nv::qt::BoxVisual& v, const host::NodeGeometry& node, const QColor& text) {
  const qreal bw = v.has_border() ? css_px(v.border_width) : 0.0;
  const qreal top = css_px(node.content.y - bw);
  const qreal left = css_px(node.content.x - bw);
  const qreal right = css_px(node.rect.width - node.content.x - node.content.width - bw);
  const qreal bottom = css_px(node.rect.height - node.content.y - node.content.height - bw);
  QString css = QStringLiteral("background-color: %1; border-radius: %2px; padding: %3px %4px %5px %6px; color: %7;")
                    .arg(css_color(v.background))
                    .arg(css_px(v.radius))
                    .arg(top)
                    .arg(right)
                    .arg(bottom)
                    .arg(left)
                    .arg(css_color(text));
  css += bw > 0.0 ? QStringLiteral(" border: %1px solid %2;").arg(bw).arg(css_color(v.border_color))
                  : QStringLiteral(" border: none;");
  return css;
}

inline bool same_rect(const NvLayoutRect& a, const NvLayoutRect& b) noexcept {
  return a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height;
}

}  // namespace nv::text_input_qt
