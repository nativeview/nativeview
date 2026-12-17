// `nv.image` GTK4 `NativeViewComponent` plugin (`GtkPicture` showing a framed paintable +
// `GtkTextureLruCache`).
#include <nv/image/gtk/component.hpp>

#include <nv/gtk/host.hpp>

#include <nv/assets/file.hpp>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/ascii.hpp>
#include <nv/host/clock.hpp>
#include <nv/host/urls.hpp>
#include <nv/image/cache_guard.hpp>
#include <nv/image/cache_abi.h>
#include <nv/image/gtk/paintable.hpp>

#include <algorithm>
#include <string>

namespace nv::image_gtk {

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

  // `asset://<rel>`: `<exe dir>/assets` under the shared nativeview-assets policy.
  if (const auto asset = nv::assets::read(uri); asset.status != NV_ASSET_NOT_HANDLED) {
    if (!asset.ok() || asset.bytes.empty()) return nullptr;
    GBytes* bytes = g_bytes_new(asset.bytes.data(), asset.bytes.size());
    tex = gdk_texture_new_from_bytes(bytes, &err);
    g_bytes_unref(bytes);
  } else if (const auto b64 = nv::image::extract_base64_data_uri(uri)) {
    const std::string b64_str(*b64);
    gsize decoded_len = 0;
    guchar* decoded = g_base64_decode(b64_str.c_str(), &decoded_len);
    if (decoded == nullptr || decoded_len == 0) {
      g_free(decoded);
      return nullptr;
    }
    GBytes* bytes = g_bytes_new_take(decoded, decoded_len);
    tex = gdk_texture_new_from_bytes(bytes, &err);
    g_bytes_unref(bytes);
  } else if (const auto local = host::local_file_path(uri)) {  // never a remote / UNC file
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

}  // namespace

GdkTexture* tint_texture(GdkTexture* src, uint32_t rgba) {
  if (src == nullptr) return nullptr;
  const int w = gdk_texture_get_width(src);
  const int h = gdk_texture_get_height(src);
  if (w <= 0 || h <= 0) return nullptr;
  constexpr uint64_t kMaxTintPixels = 64u * 1024u * 1024u;
  if (static_cast<uint64_t>(w) * static_cast<uint64_t>(h) > kMaxTintPixels) return nullptr;
  const gsize stride = static_cast<gsize>(w) * 4u;
  const gsize total_bytes = stride * static_cast<gsize>(h);
  auto* buf = static_cast<uint8_t*>(g_try_malloc(total_bytes));
  if (buf == nullptr) return nullptr;
  gdk_texture_download(src, buf, stride);
  // `gdk_texture_download` writes B8G8R8A8 premultiplied on little-endian.
  const uint32_t tr = rgba & 0xFFu;
  const uint32_t tg = (rgba >> 8u) & 0xFFu;
  const uint32_t tb = (rgba >> 16u) & 0xFFu;
  const uint32_t ta = (rgba >> 24u) & 0xFFu;
  for (gsize i = 0u; i + 3u < total_bytes; i += 4u) {
    const uint32_t a = (static_cast<uint32_t>(buf[i + 3u]) * ta + 127u) / 255u;
    buf[i + 0u] = static_cast<uint8_t>((tb * a + 127u) / 255u);
    buf[i + 1u] = static_cast<uint8_t>((tg * a + 127u) / 255u);
    buf[i + 2u] = static_cast<uint8_t>((tr * a + 127u) / 255u);
    buf[i + 3u] = static_cast<uint8_t>(a);
  }
  GBytes* bytes = g_bytes_new_take(buf, total_bytes);
  GdkTexture* out = gdk_memory_texture_new(w, h, GDK_MEMORY_B8G8R8A8_PREMULTIPLIED, bytes, stride);
  g_bytes_unref(bytes);
  return out;
}

// -----------------------------------------------------------------------------
// GtkTextureLruCache (backed by `nv_image_cache_*` C ABI)
// -----------------------------------------------------------------------------

void GtkTextureLruCache::evict_texture(uintptr_t handle, void*) noexcept {
  if (handle != 0u) g_object_unref(reinterpret_cast<GdkTexture*>(handle));
}

GtkTextureLruCache::GtkTextureLruCache(size_t max_entries)
    : max_entries_(std::max<size_t>(1u, max_entries)) {
  cache_ = nv_image_cache_create(static_cast<uint32_t>(max_entries_), SIZE_MAX,
                                  &GtkTextureLruCache::evict_texture, nullptr);
}

GtkTextureLruCache::~GtkTextureLruCache() {
  if (cache_ != nullptr) {
    nv_image_cache_destroy(static_cast<NvImageCache*>(cache_));
    cache_ = nullptr;
  }
}

size_t GtkTextureLruCache::size() const noexcept {
  if (cache_ == nullptr) return 0u;
  size_t entries = 0u;
  return nv_image_cache_stats(static_cast<const NvImageCache*>(cache_), &entries, nullptr) != 0u
             ? entries
             : 0u;
}

GdkTexture* GtkTextureLruCache::get(const nv::image::ImageSource& src) {
  if (src.url.empty() && src.encoded.empty()) return nullptr;
  if (src.is_url()) return get(src, src.url);
  const std::string key = nv::image::image_cache_key(src);
  return get(src, key);
}

GdkTexture* GtkTextureLruCache::get(const nv::image::ImageSource& src, std::string_view cache_key) {
  if (cache_ == nullptr || cache_key.empty() || (src.url.empty() && src.encoded.empty())) {
    return nullptr;
  }
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(cache_key.data());
  const uint64_t now_ms = host::steady_now_ms();
  auto* c = static_cast<NvImageCache*>(cache_);

  NvImageLookupResult res{};
  const uint8_t status =
      nv_image_cache_lookup(c, key_ptr, cache_key.size(), 0.0f, 0.0f, now_ms, &res);
  if (status == NV_IMAGE_LOOKUP_HIT && res.user_handle != 0u) {
    ++hits_;
    return reinterpret_cast<GdkTexture*>(res.user_handle);
  }
  if (status != NV_IMAGE_LOOKUP_MISS) return nullptr;

  ++misses_;
  nv::image::InFlightCancelGuard cancel_guard(c, key_ptr, cache_key.size(), res.bucket,
                                               res.generation);
  GdkTexture* decoded = src.is_url() ? decode_url(src.url) : decode_bytes(src.encoded);
  if (decoded == nullptr) {
    cancel_guard.disarm();
    nv_image_cache_fail(c, key_ptr, cache_key.size(), res.bucket, res.generation, now_ms);
    return nullptr;
  }

  const uint32_t w = static_cast<uint32_t>(std::max(0, gdk_texture_get_width(decoded)));
  const uint32_t h = static_cast<uint32_t>(std::max(0, gdk_texture_get_height(decoded)));
  const size_t bytes = std::max<size_t>(1u, static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  const uint8_t inserted = nv_image_cache_deliver(
      c, key_ptr, cache_key.size(), res.bucket, res.generation, w, h, bytes,
      reinterpret_cast<uintptr_t>(decoded), now_ms);
  cancel_guard.disarm();
  if (inserted != 0u) return decoded;
  g_object_unref(decoded);
  return nullptr;
}

void GtkTextureLruCache::clear() {
  if (cache_ != nullptr) {
    nv_image_cache_trim(static_cast<NvImageCache*>(cache_), NV_MEMORY_PRESSURE_CRITICAL);
  }
}

// -----------------------------------------------------------------------------
// GtkImageComponent
// -----------------------------------------------------------------------------

uint16_t GtkImageComponent::subtag(const host::SceneReader&, const host::SceneTables& tables,
                                   uint32_t index) const noexcept {
  if (tables.accessibility.has(index)) {
    if (const auto explicit_role =
            tables.accessibility.at(index).opt_u32(NV_TABLE_ACCESSIBILITY_ROLE)) {
      return static_cast<uint16_t>(nv::gtk::aria_role_to_gtk(static_cast<uint8_t>(*explicit_role)));
    }
  }
  return static_cast<uint16_t>(GTK_ACCESSIBLE_ROLE_IMG);
}

void GtkImageComponent::on_drop(void* ctx, uint32_t node_id) noexcept {
  auto* self = static_cast<GtkImageComponent*>(ctx);
  self->mounted_needs_texture_.erase(node_id);
  self->pending_texture_resolve_.erase(node_id);
}

void GtkImageComponent::on_update(void* ctx, uint32_t node_id,
                                  const nv::image::ImagePaintState::Entry&,
                                  nv::image::ChangeFlags changes) {
  auto* self = static_cast<GtkImageComponent*>(ctx);
  if (nv::image::has_change(changes,
                             nv::image::ChangeFlags::Source | nv::image::ChangeFlags::Tint)) {
    self->pending_texture_resolve_.insert(node_id);
  }
}

void GtkImageComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables&,
                                      const host::TableReader& table,
                                      std::span<const uint32_t> dirty_owners,
                                      std::span<const uint32_t> detached_owners,
                                      std::span<const uint32_t> resource_dirty_owners,
                                      host::ResourceBinder& binder, host::ResourceLookup resources,
                                      bool full) {
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                       resources, {}, full, &GtkImageComponent::on_drop, this,
                       &GtkImageComponent::on_update, this);
}

void GtkImageComponent::mount_batch(nv::gtk::GtkNativeSyncContext&, const host::SceneReader&,
                                    const host::SceneTables&,
                                    std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) {
  for (const auto& item : items) {
    const auto role = static_cast<GtkAccessibleRole>(host::tag_subtag(item.tag));
    GtkWidget* w = GTK_WIDGET(g_object_new(GTK_TYPE_PICTURE, "accessible-role", role, nullptr));
    gtk_picture_set_can_shrink(GTK_PICTURE(w), TRUE);
    // The framed paintable places the texture itself; the picture hands it the whole widget box.
#if GTK_CHECK_VERSION(4, 8, 0)
    gtk_picture_set_content_fit(GTK_PICTURE(w), GTK_CONTENT_FIT_FILL);
#else
    gtk_picture_set_keep_aspect_ratio(GTK_PICTURE(w), FALSE);
#endif
    *item.handle = w;
    mounted_needs_texture_.insert(item.id);
  }
}

void GtkImageComponent::sync_batch(nv::gtk::GtkNativeSyncContext& ctx, const host::SceneReader& scene,
                                   const host::SceneTables& tables, const host::TableReader&,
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
    const bool nearest = entry->sampling == NV_IMAGE_SAMPLING_NEAREST;
    framed_paintable_set(gtk_picture_get_paintable(GTK_PICTURE(w)), entry->framing, nearest);
    if (ctx.host != nullptr) {
      const auto role = static_cast<GtkAccessibleRole>(subtag(scene, tables, item.index));
      const bool has_explicit_label =
          tables.accessibility.has(item.index) &&
          !tables.accessibility.at(item.index).str(NV_TABLE_ACCESSIBILITY_LABEL, scene).empty();
      ctx.host->update_native_semantics(item.id, [&](nv::gtk::GtkNodeSemantics& s) {
        s.role = role;
        if (!has_explicit_label) s.label = entry->alt;
      });
    }
    const bool had_pending = pending_texture_resolve_.erase(item.id) > 0u;
    const bool had_mount = mounted_needs_texture_.erase(item.id) > 0u;
    if (!had_pending && !had_mount) continue;

    GdkTexture* tex =
        entry->empty() ? nullptr : cache_.get(entry->source_view(), entry->cache_key_view());
    if (tex != nullptr && entry->tint.has_value()) {
      GdkTexture* tinted = tint_texture(tex, *entry->tint);
      GdkPaintable* framed = tinted != nullptr ? framed_paintable_new(tinted, entry->framing, nearest) : nullptr;
      gtk_picture_set_paintable(GTK_PICTURE(w), framed);
      if (framed != nullptr) g_object_unref(framed);
      if (tinted != nullptr) g_object_unref(tinted);
    } else if (framed_paintable_texture(gtk_picture_get_paintable(GTK_PICTURE(w))) != tex) {
      GdkPaintable* framed = tex != nullptr ? framed_paintable_new(tex, entry->framing, nearest) : nullptr;
      gtk_picture_set_paintable(GTK_PICTURE(w), framed);
      if (framed != nullptr) g_object_unref(framed);
    }
  }
}

void GtkImageComponent::unmount_batch(nv::gtk::GtkNativeSyncContext&,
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

void GtkTextureLruCache::trim_memory(NvMemoryPressureLevel level) noexcept {
  if (cache_ != nullptr) {
    (void)nv_image_cache_trim(static_cast<NvImageCache*>(cache_), static_cast<uint8_t>(level));
  }
}

void GtkImageComponent::prune_resources() noexcept { cache_.clear(); }

void GtkImageComponent::on_memory_pressure(NvMemoryPressureLevel level) noexcept {
  cache_.trim_memory(level);
}

std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_image_component() {
  return std::make_unique<GtkImageComponent>();
}

}  // namespace nv::image_gtk
