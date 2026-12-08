// Internal shared `QPainter` swatch + alpha checkerboard + monospace hex painter used by both
// Qt Widgets (`Widget.cpp`) and Qt Quick (`Quick.cpp`) `nv.color_picker` leaves.
#pragma once

#include <nv/color_picker/state.hpp>
#include <nv/qt/text.hpp>

#include <QColor>
#include <QFont>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QRectF>

#include <algorithm>
#include <cmath>

namespace nv::color_picker_qt::detail {

[[nodiscard]] inline QColor to_qcolor(host::Rgba c) noexcept { return QColor(c.r(), c.g(), c.b(), c.a()); }

inline void paint_color_picker_swatch_qt(QPainter& p, const color_picker::ColorPickerGeometry& g,
                                         const color_picker::ColorPickerEntry& entry) {
  if (g.draw_surface && g.surface_color.a() > 0u) {
    p.setPen(Qt::NoPen);
    p.setBrush(to_qcolor(g.surface_color));
    p.drawRoundedRect(QRectF(0.0, 0.0, g.width, g.height), g.radius, g.radius);
  }
  if (g.draw_border && g.border_width > 0.0f && g.border_color.a() > 0u) {
    const float half = g.border_width * 0.5f;
    const float ir = std::max(0.0f, g.radius - half);
    p.setBrush(Qt::NoBrush);
    p.setPen(QPen(to_qcolor(g.border_color), g.border_width));
    p.drawRoundedRect(QRectF(half, half, std::max(0.0f, g.width - g.border_width),
                             std::max(0.0f, g.height - g.border_width)),
                      ir, ir);
  }

  if (g.swatch_w > 0.0f && g.swatch_h > 0.0f) {
    const QRectF swatch_rc(g.swatch_x, g.swatch_y, g.swatch_w, g.swatch_h);
    if (g.draw_checkerboard) {
      p.save();
      QPainterPath clip;
      clip.addRoundedRect(swatch_rc, g.swatch_radius, g.swatch_radius);
      p.setClipPath(clip, Qt::IntersectClip);
      p.setRenderHint(QPainter::Antialiasing, false);
      p.setPen(Qt::NoPen);
      p.setBrush(to_qcolor(g.checker_light));
      p.drawRect(swatch_rc);
      p.setBrush(to_qcolor(g.checker_dark));
      const float tile = g.checker_size;
      const int cols = std::max(0, static_cast<int>(std::ceil(g.swatch_w / tile)));
      const int rows = std::max(0, static_cast<int>(std::ceil(g.swatch_h / tile)));
      for (int r = 0; r < rows; ++r) {
        const float y = g.swatch_y + static_cast<float>(r) * tile;
        for (int c = 0; c < cols; ++c) {
          if (((r + c) & 1) == 1) {
            p.drawRect(QRectF(g.swatch_x + static_cast<float>(c) * tile, y, tile, tile));
          }
        }
      }
      p.restore();
    }

    if (g.swatch_color.a() > 0u) {
      p.setPen(Qt::NoPen);
      p.setBrush(to_qcolor(g.swatch_color));
      p.drawRoundedRect(swatch_rc, g.swatch_radius, g.swatch_radius);
    }

    if (g.inner_border_color.a() > 0u) {
      p.setBrush(Qt::NoBrush);
      p.setPen(QPen(to_qcolor(g.inner_border_color), 1.0));
      const float ir = std::max(0.0f, g.swatch_radius - 0.5f);
      p.drawRoundedRect(
          QRectF(g.swatch_x + 0.5f, g.swatch_y + 0.5f, std::max(0.0f, g.swatch_w - 1.0f),
                 std::max(0.0f, g.swatch_h - 1.0f)),
          ir, ir);
    }
  }

  if (g.show_hex && g.text_right > g.text_left && g.text_color.a() > 0u) {
    char rgb_buf[7]{};
    char rgba_buf[9]{};
    const std::string_view hex =
        (entry.supports_alpha && g.swatch_color.a() < 255u)
            ? color_picker::format_hex_rgba(g.swatch_color, rgba_buf)
            : color_picker::format_hex_rgb(g.swatch_color, rgb_buf);
    QFont font;
    if (!entry.style.font_family.empty()) {
      font.setFamily(nv::qt::scene_string(entry.style.font_family));
    } else {
      font.setStyleHint(QFont::Monospace);
      font.setFixedPitch(true);
    }
    font.setPixelSize(std::max(1, static_cast<int>(std::lround(entry.style.font_size.value_or(12.0f)))));
    font.setWeight(static_cast<QFont::Weight>(std::clamp<int>(entry.style.font_weight.value_or(500u), 100, 900)));
    const QRectF text_rc(g.text_left, 0.0, g.text_right - g.text_left, g.height);
    p.save();
    p.setClipRect(text_rc, Qt::IntersectClip);
    p.setFont(font);
    p.setPen(to_qcolor(g.text_color));
    const int align = Qt::AlignVCenter | (entry.rtl ? Qt::AlignRight : Qt::AlignLeft);
    p.drawText(text_rc, align | Qt::TextSingleLine, nv::qt::scene_string(hex));
    p.restore();
  }
}

}  // namespace nv::color_picker_qt::detail
