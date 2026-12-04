// `nve.image` GTK4 `NativeViewComponent` plugin (`GtkPicture` + `GtkTextureLruCache`).
#include <nve/image/gtk/image_component.hpp>

#include <nve/generated/nve_tables.generated.h>
#include <nve/host/ascii.hpp>
#include <nve/host/clock.hpp>
#include <nve/host/urls.hpp>
#include <nve/image/image_cache_abi.h>

#include <algorithm>
#include <string>
#include <vector>

namespace nve::image_gtk {

namespace {

using host::ascii_starts_with_ci;

GdkTexture* decode_bytes(std::span<const uint8_t> data) {
  GError* err = nullptr;
  GBytes* bytes = g_bytes_new(data.data(), data.size());
  GdkTexture* tex = gdk_texture_new_from_bytes(bytes, &err);
  g_bytes_unref(bytes);
  g_clear_error(&err);
  return tex;
}

GdkTexture* decode_url(std::string_view uri) {
  if (uri.empty()) return nullptr;

  GError* err = nullptr;
  GdkTexture* tex = nullptr;

  if (ascii_starts_with_ci(uri, "data:image/")) {
    const size_t marker = uri.find(";base64,");
    if (marker == std::string_view::npos) return nullptr;
    const std::string b64(uri.substr(marker + 8u));
    if (b64.empty()) return nullptr;
    gsize decoded_len = 0;
    guchar* decoded = g_base64_decode(b64.c_str(), &decoded_len);
    if (decoded == nullptr || decoded_len == 0) {
      g_free(decoded);
      return nullptr;
    }
    GBytes* bytes = g_bytes_new_take(decoded, decoded_len);
    tex = gdk_texture_new_from_bytes(bytes, &err);
    g_bytes_unref(bytes);
  } else if (const auto local = host::local_image_path(uri)) {  // never a remote / UNC file
    gchar* filename = nullptr;
    if (ascii_starts_with_ci(uri, "file:")) {  // percent-decoded by GLib
      const std::string uri_str(uri);
      filename = g_filename_from_uri(uri_str.c_str(), nullptr, &err);
      g_clear_error(&err);
    }
    const std::string path = filename != nullptr ? std::string(filename) : std::string(*local);
    g_free(filename);
    // GLib decoded the URL: the decoded path must still be local (never `//host/...`).
    if (host::local_decoded_path(path)) tex = gdk_texture_new_from_filename(path.c_str(), &err);
  }

  if (err != nullptr) g_clear_error(&err);
  return tex;
}

GdkTexture* tint_texture(GdkTexture* src, uint32_t rgba) {
  const int w = gdk_texture_get_width(src);
  const int h = gdk_texture_get_height(src);
  if (w <= 0 || h <= 0) return nullptr;
  const gsize stride = static_cast<gsize>(w) * 4u;
  std::vector<uint8_t> buf(stride * static_cast<gsize>(h));
  gdk_texture_download(src, buf.data(), stride);
  // `gdk_texture_download` writes B8G8R8A8 premultiplied on little-endian.
  const uint32_t tr = rgba & 0xFFu;
  const uint32_t tg = (rgba >> 8u) & 0xFFu;
  const uint32_t tb = (rgba >> 16u) & 0xFFu;
  const uint32_t ta = (rgba >> 24u) & 0xFFu;
  for (size_t i = 0u; i + 3u < buf.size(); i += 4u) {
    const uint32_t a = (static_cast<uint32_t>(buf[i + 3u]) * ta + 127u) / 255u;
    buf[i + 0u] = static_cast<uint8_t>((tb * a + 127u) / 255u);
    buf[i + 1u] = static_cast<uint8_t>((tg * a + 127u) / 255u);
    buf[i + 2u] = static_cast<uint8_t>((tr * a + 127u) / 255u);
    buf[i + 3u] = static_cast<uint8_t>(a);
  }
  GBytes* bytes = g_bytes_new(buf.data(), buf.size());
  GdkTexture* out = gdk_memory_texture_new(w, h, GDK_MEMORY_B8G8R8A8_PREMULTIPLIED, bytes, stride);
  g_bytes_unref(bytes);
  return out;
}

#if GTK_CHECK_VERSION(4, 8, 0)
GtkContentFit content_fit(uint8_t fit) noexcept {
  switch (fit) {
    case NVE_IMAGE_FIT_CONTAIN: return GTK_CONTENT_FIT_CONTAIN;
    case NVE_IMAGE_FIT_FILL: return GTK_CONTENT_FIT_FILL;
    case NVE_IMAGE_FIT_NONE:
    case NVE_IMAGE_FIT_SCALE_DOWN: return GTK_CONTENT_FIT_SCALE_DOWN;
    default: return GTK_CONTENT_FIT_COVER;
  }
}
#endif

GtkAccessibleRole aria_role_to_gtk(uint8_t role) noexcept {
  switch (role) {
    case NVE_ARIA_ROLE_BUTTON: return GTK_ACCESSIBLE_ROLE_BUTTON;
    case NVE_ARIA_ROLE_LINK: return GTK_ACCESSIBLE_ROLE_LINK;
    case NVE_ARIA_ROLE_PRESENTATION: return GTK_ACCESSIBLE_ROLE_PRESENTATION;
    case NVE_ARIA_ROLE_IMAGE:
    default: return GTK_ACCESSIBLE_ROLE_IMG;
  }
}

}  // namespace

// -----------------------------------------------------------------------------
// GtkTextureLruCache (backed by `nve_image_cache_*` C ABI)
// -----------------------------------------------------------------------------

void GtkTextureLruCache::evict_texture(uintptr_t handle, void* ctx) noexcept {
  if (handle != 0u) g_object_unref(reinterpret_cast<GdkTexture*>(handle));
  if (auto* self = static_cast<GtkTextureLruCache*>(ctx); self != nullptr && self->size_ > 0u) {
    --self->size_;
  }
}

GtkTextureLruCache::GtkTextureLruCache(size_t max_entries)
    : max_entries_(std::max<size_t>(1u, max_entries)) {
  cache_ = nve_image_cache_create(static_cast<uint32_t>(max_entries_), SIZE_MAX,
                                  &GtkTextureLruCache::evict_texture, this);
}

GtkTextureLruCache::~GtkTextureLruCache() {
  if (cache_ != nullptr) {
    nve_image_cache_destroy(static_cast<NveImageCache*>(cache_));
    cache_ = nullptr;
  }
}

GdkTexture* GtkTextureLruCache::get(const nve::image::ImageSource& src) {
  if ((src.url.empty() && src.encoded.empty()) || cache_ == nullptr) return nullptr;
  const std::string key = nve::image::image_cache_key(src);
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(key.data());
  const uint64_t now_ms = host::steady_now_ms();
  auto* c = static_cast<NveImageCache*>(cache_);

  NveImageLookupResult res{};
  const uint8_t status = nve_image_cache_lookup(c, key_ptr, key.size(), 0.0f, 0.0f, now_ms, &res);
  if (status == NVE_IMAGE_LOOKUP_HIT && res.user_handle != 0u) {
    ++hits_;
    return reinterpret_cast<GdkTexture*>(res.user_handle);
  }
  if (status == NVE_IMAGE_LOOKUP_INVALID || status == NVE_IMAGE_LOOKUP_FAILED_BACKOFF) {
    return nullptr;
  }

  ++misses_;
  GdkTexture* decoded = src.is_url() ? decode_url(src.url) : decode_bytes(src.encoded);
  if (decoded == nullptr) {
    nve_image_cache_fail(c, key_ptr, key.size(), res.bucket, res.generation, now_ms);
    return nullptr;
  }

  const uint32_t w = static_cast<uint32_t>(std::max(0, gdk_texture_get_width(decoded)));
  const uint32_t h = static_cast<uint32_t>(std::max(0, gdk_texture_get_height(decoded)));
  const size_t bytes = std::max<size_t>(1u, static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  const uint8_t inserted = nve_image_cache_deliver(
      c, key_ptr, key.size(), res.bucket, res.generation, w, h, bytes,
      reinterpret_cast<uintptr_t>(decoded), now_ms);
  if (inserted != 0u) {
    ++size_;
    return decoded;
  }
  g_object_unref(decoded);
  return nullptr;
}

void GtkTextureLruCache::clear() {
  if (cache_ != nullptr) {
    nve_image_cache_trim(static_cast<NveImageCache*>(cache_), NVE_MEMORY_PRESSURE_CRITICAL);
  }
  size_ = 0u;
}

// -----------------------------------------------------------------------------
// GtkImageComponent
// -----------------------------------------------------------------------------

uint16_t GtkImageComponent::subtag(const host::SceneReader&, const host::SceneTables& tables,
                                   uint32_t index) const noexcept {
  uint8_t role = NVE_ARIA_ROLE_IMAGE;
  if (tables.accessibility.has(index)) {
    if (const auto explicit_role =
            tables.accessibility.at(index).opt_u32(NVE_TABLE_ACCESSIBILITY_ROLE)) {
      role = static_cast<uint8_t>(*explicit_role);
    }
  }
  return static_cast<uint16_t>(aria_role_to_gtk(role));
}

void GtkImageComponent::on_drop(void* ctx, uint32_t node_id) noexcept {
  auto* self = static_cast<GtkImageComponent*>(ctx);
  self->mounted_needs_texture_.erase(node_id);
  self->pending_texture_resolve_.erase(node_id);
}

void GtkImageComponent::on_update(void* ctx, uint32_t node_id,
                                  const nve::image::ImagePaintState::Entry&, bool source_changed,
                                  bool visual_changed) {
  auto* self = static_cast<GtkImageComponent*>(ctx);
  if (source_changed || visual_changed) {
    // Only re-resolve the texture when the source or tint changed (fit-only changes don't hit LRU
    // when source is unchanged — handled via `source_changed`, plus tint updates).
    if (source_changed) self->pending_texture_resolve_.insert(node_id);
  }
}

void GtkImageComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables&,
                                      const host::TableReader& table,
                                      std::span<const uint32_t> dirty_owners,
                                      std::span<const uint32_t> detached_owners,
                                      std::span<const uint32_t> resource_dirty_owners,
                                      host::ResourceBinder& binder, host::ResourceLookup resources,
                                      bool full) {
  // Capture pre-update tints for dirty owners so a tint-only edit re-resolves without touching LRU
  // on ALT-only edits.
  std::vector<std::pair<uint32_t, std::optional<uint32_t>>> prev_tints;
  prev_tints.reserve(dirty_owners.size());
  for (const uint32_t nid : dirty_owners) {
    if (const auto* e = state_.find(nid)) prev_tints.emplace_back(nid, e->tint);
  }
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                       resources, {}, full, &GtkImageComponent::on_drop, this,
                       &GtkImageComponent::on_update, this);
  for (const auto& [nid, old_tint] : prev_tints) {
    if (const auto* e = state_.find(nid); e != nullptr && e->tint != old_tint) {
      pending_texture_resolve_.insert(nid);
    }
  }
}

void GtkImageComponent::mount_batch(nve::gtk::GtkNativeSyncContext&, const host::SceneReader&,
                                    const host::SceneTables&,
                                    std::span<host::MountItem<GtkWidget*>> items) {
  for (const auto& item : items) {
    const auto role = static_cast<GtkAccessibleRole>(host::tag_subtag(item.tag));
    GtkWidget* w = GTK_WIDGET(g_object_new(GTK_TYPE_PICTURE, "accessible-role", role, nullptr));
    gtk_picture_set_can_shrink(GTK_PICTURE(w), TRUE);
    *item.handle = w;
    mounted_needs_texture_.insert(item.id);
  }
}

void GtkImageComponent::sync_batch(nve::gtk::GtkNativeSyncContext&, const host::SceneReader&,
                                   const host::SceneTables&, const host::TableReader&,
                                   std::span<const host::SyncItem<GtkWidget*>> items,
                                   std::span<const uint32_t> detached_owners) {
  for (const uint32_t nid : detached_owners) {
    mounted_needs_texture_.erase(nid);
    pending_texture_resolve_.erase(nid);
  }
  for (const auto& item : items) {
    if (item.handle == nullptr || *item.handle == nullptr) continue;
    GtkWidget* w = *item.handle;
    const auto* entry = state_.find(item.id);
    if (entry == nullptr) continue;
#if GTK_CHECK_VERSION(4, 8, 0)
    gtk_picture_set_content_fit(GTK_PICTURE(w), content_fit(entry->fit));
#endif
    const bool had_pending = pending_texture_resolve_.erase(item.id) > 0u;
    const bool had_mount = mounted_needs_texture_.erase(item.id) > 0u;
    const bool needs_resolve = had_pending || had_mount;
    if (!needs_resolve) continue;

    GdkTexture* tex = entry->empty() ? nullptr : cache_.get(entry->source_view());
    if (tex != nullptr && entry->tint.has_value()) {
      GdkTexture* tinted = tint_texture(tex, *entry->tint);
      gtk_picture_set_paintable(GTK_PICTURE(w), tinted != nullptr ? GDK_PAINTABLE(tinted) : nullptr);
      if (tinted != nullptr) g_object_unref(tinted);
    } else {
      GdkPaintable* paintable = tex != nullptr ? GDK_PAINTABLE(tex) : nullptr;
      if (gtk_picture_get_paintable(GTK_PICTURE(w)) != paintable) {
        gtk_picture_set_paintable(GTK_PICTURE(w), paintable);
      }
    }
  }
}

void GtkImageComponent::unmount_batch(nve::gtk::GtkNativeSyncContext&,
                                      std::span<host::UnmountItem<GtkWidget*>> items) {
  for (const auto& item : items) {
    mounted_needs_texture_.erase(item.id);
    pending_texture_resolve_.erase(item.id);
  }
}

void GtkImageComponent::clear() noexcept {
  mounted_needs_texture_.clear();
  pending_texture_resolve_.clear();
  state_.clear();
  cache_.clear();
}

void GtkImageComponent::prune_resources() noexcept { cache_.clear(); }

std::unique_ptr<nve::gtk::GtkNativeViewComponent> make_image_component() {
  return std::make_unique<GtkImageComponent>();
}

}  // namespace nve::image_gtk
