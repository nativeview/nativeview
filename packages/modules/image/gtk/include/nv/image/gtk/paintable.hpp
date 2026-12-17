// `GdkPaintable` drawing one texture under a `nv::media_fit::Framing` (fit, position, view box).
#pragma once

#include <gtk/gtk.h>

#include <nv/media_fit/placement.hpp>

namespace nv::image_gtk {

/// New paintable showing `texture` (borrowed with a new reference; may be `nullptr`) framed by
/// `framing`, sampled nearest-neighbour when `nearest`. Its intrinsic size is the texture's.
[[nodiscard]] GdkPaintable* framed_paintable_new(GdkTexture* texture,
                                                 const nv::media_fit::Framing& framing, bool nearest);

/// Whether `paintable` came from `framed_paintable_new`.
[[nodiscard]] bool is_framed_paintable(GdkPaintable* paintable) noexcept;

/// The texture `paintable` shows (borrowed), or `nullptr`.
[[nodiscard]] GdkTexture* framed_paintable_texture(GdkPaintable* paintable) noexcept;

/// Updates the framing and sampling, invalidating the contents when either changed.
void framed_paintable_set(GdkPaintable* paintable, const nv::media_fit::Framing& framing,
                          bool nearest) noexcept;

}  // namespace nv::image_gtk
