#import "NveAppleImageCache.h"
#import "NveAppleImageDecoder.h"

#import <dispatch/dispatch.h>

#include <nve/generated/nve_image_cache_policy.generated.h>
#include <nve/host/image_cache_abi.h>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <deque>
#include <functional>
#include <mutex>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nve::apple {

namespace {

constexpr size_t kMaxPendingDecodeJobs = NVE_MAX_PENDING_DECODE_JOBS;
constexpr size_t kMaxConcurrentDecoders = 4u;
constexpr size_t kMaxDimensionEntries = 1024u;
/// Bound on callbacks waiting for queue space (stale ones belong to long-removed views).
constexpr size_t kMaxDeferred = 1024u;

uint64_t steady_now_ms() noexcept {
  using namespace std::chrono;
  return static_cast<uint64_t>(duration_cast<milliseconds>(steady_clock::now().time_since_epoch()).count());
}

std::string make_inflight_key(std::string_view src_key, uint16_t bucket) {
  if (bucket == 0u) return std::string(src_key);
  std::string out(src_key);
  out.append("#b");
  out.append(std::to_string(bucket));
  return out;
}

}  // namespace

struct AppleImageCache::Impl : std::enable_shared_from_this<AppleImageCache::Impl> {
  using Callback = void (^)(NvePlatformImage * _Nullable);
  using DecodeFn = std::function<DecodedAppleImage(std::optional<uint16_t>)>;

  struct StoredImage {
    NvePlatformImage *image = nil;
    size_t bytes = 0u;
  };

  struct Waiters {
    uint64_t gen = 0u;
    std::vector<Callback> callbacks;
  };

  struct Job {
    std::string src_key;
    std::string inflight_key;
    uint16_t bucket = 0u;
    uint32_t cache_gen = 1u;
    uint64_t gen = 0u;
    std::optional<uint16_t> explicit_bucket;
    DecodeFn decode;
    std::shared_ptr<Waiters> waiters;
  };

  static void evict_stored(uintptr_t handle, void *ctx) noexcept {
    auto *stored = reinterpret_cast<StoredImage *>(handle);
    if (stored == nullptr) return;
    if (auto *self = static_cast<Impl *>(ctx); self != nullptr) {
      self->entry_count.fetch_sub(1u, std::memory_order_relaxed);
      self->total_bytes.fetch_sub(stored->bytes, std::memory_order_relaxed);
    }
    delete stored;
  }

  Impl(size_t max_entries, size_t max_bytes_budget, std::function<void()> gate)
      : decode_gate(std::move(gate)),
        capacity(std::max<size_t>(1u, max_entries)),
        max_bytes(std::max<size_t>(1u, max_bytes_budget)),
        drain_group(dispatch_group_create()) {
    cache = nve_image_cache_create(static_cast<uint32_t>(capacity), max_bytes, &Impl::evict_stored, this);
  }

  ~Impl() {
    if (cache != nullptr) {
      nve_image_cache_destroy(cache);
      cache = nullptr;
    }
  }

  std::function<void()> decode_gate;
  mutable std::mutex mu;
  NveImageCache *cache = nullptr;
  size_t capacity;
  size_t max_bytes;
  std::atomic<size_t> entry_count{0u};
  std::atomic<size_t> total_bytes{0u};
  uint64_t generation = 1u;
  bool destroyed = false;
  /// Bounded FIFO natural-size metadata so lookups compute the exact bucket the decoder inserts.
  std::unordered_map<std::string, CGSize> dimensions;
  std::deque<std::string> dimension_order;
  std::unordered_map<std::string, std::shared_ptr<Waiters>> in_flight;
  std::deque<Job> jobs;
  std::deque<Callback> deferred;
  size_t active_pumps = 0u;
  dispatch_group_t drain_group;

  void record_dimensions_locked(const std::string &src_key, CGSize natural) {
    const bool readable = natural.width > 0.0 && natural.height > 0.0;
    if (!readable && dimensions.count(src_key) != 0u) return;
    if (dimensions.insert_or_assign(src_key, readable ? natural : CGSizeZero).second) {
      dimension_order.push_back(src_key);
      if (dimension_order.size() > kMaxDimensionEntries) {
        dimensions.erase(dimension_order.front());
        dimension_order.pop_front();
      }
    }
  }

  bool deliver_to_cache(const std::string &src_key, uint16_t bucket, uint32_t cache_gen,
                        const DecodedAppleImage &decoded, uint64_t now_ms) {
    if (decoded.image == nil || cache == nullptr) return false;
    {
      std::lock_guard<std::mutex> lock(mu);
      record_dimensions_locked(src_key, decoded.natural);
    }
    const size_t bytes = std::max<size_t>(1u, decoded.bytes);
    auto *stored = new StoredImage{decoded.image, bytes};
    const uint32_t w = static_cast<uint32_t>(std::max(1.0, decoded.natural.width));
    const uint32_t h = static_cast<uint32_t>(std::max(1.0, decoded.natural.height));
    const uint8_t ok = nve_image_cache_deliver(
        cache,
        reinterpret_cast<const uint8_t *>(src_key.data()),
        src_key.size(),
        bucket,
        cache_gen,
        w,
        h,
        bytes,
        reinterpret_cast<uintptr_t>(stored),
        now_ms);
    if (ok != 0u) {
      entry_count.fetch_add(1u, std::memory_order_relaxed);
      total_bytes.fetch_add(bytes, std::memory_order_relaxed);
      return true;
    }
    delete stored;
    return false;
  }

  /// Shared lookup → sync decode or deduplicated bounded async enqueue for every source kind.
  NvePlatformImage * _Nullable lookup_or_load(
      const std::string &src_key, CGSize target_px, ImageResizeMode mode, bool async_allowed,
      Callback _Nullable on_ready, DecodeFn decode) {
    if (cache == nullptr) return nil;
    const uint64_t now_ms = steady_now_ms();
    const float tw = (mode == ImageResizeMode::Center) ? 0.0f : static_cast<float>(std::max(0.0, target_px.width));
    const float th = (mode == ImageResizeMode::Center) ? 0.0f : static_cast<float>(std::max(0.0, target_px.height));
    NveImageLookupResult res{};
    const uint8_t status = nve_image_cache_lookup(
        cache,
        reinterpret_cast<const uint8_t *>(src_key.data()),
        src_key.size(),
        tw,
        th,
        now_ms,
        &res);
    if (status == NVE_IMAGE_LOOKUP_HIT && res.user_handle != 0u) {
      return reinterpret_cast<StoredImage *>(res.user_handle)->image;
    }
    std::optional<uint16_t> explicit_bucket;
    uint64_t local_gen = 1u;
    {
      std::lock_guard<std::mutex> lock(mu);
      local_gen = generation;
      if (auto dims = dimensions.find(src_key); dims != dimensions.end() && dims->second.width > 0.0) {
        explicit_bucket = compute_target_bucket(dims->second, target_px, mode);
      }
    }
    if (!async_allowed || on_ready == nil) {
      DecodedAppleImage decoded = decode(explicit_bucket);
      if (decoded.image == nil) {
        if (status == NVE_IMAGE_LOOKUP_MISS) {
          nve_image_cache_cancel(cache, reinterpret_cast<const uint8_t *>(src_key.data()), src_key.size(),
                                 res.bucket, res.generation);
        }
        return nil;
      }
      deliver_to_cache(src_key, res.bucket, res.generation, decoded, now_ms);
      return decoded.image;
    }
    std::lock_guard<std::mutex> lock(mu);
    if (destroyed) return nil;
    if (generation != local_gen) {
      deliver_async({[on_ready copy]}, nil);
      return nil;
    }
    const std::string inflight_key = make_inflight_key(src_key, res.bucket);
    std::shared_ptr<Waiters> &slot = in_flight[inflight_key];
    if (slot && slot->gen >= local_gen) {
      slot->callbacks.push_back([on_ready copy]);
      return nil;
    }
    if (jobs.size() >= kMaxPendingDecodeJobs) {
      in_flight.erase(inflight_key);
      if (status == NVE_IMAGE_LOOKUP_MISS) {
        nve_image_cache_cancel(cache, reinterpret_cast<const uint8_t *>(src_key.data()), src_key.size(),
                               res.bucket, res.generation);
      }
      if (deferred.size() >= kMaxDeferred) deferred.pop_front();
      deferred.push_back([on_ready copy]);
      return nil;
    }
    slot = std::make_shared<Waiters>(Waiters{local_gen, {[on_ready copy]}});
    jobs.push_back(Job{src_key, inflight_key, res.bucket, res.generation, local_gen, explicit_bucket,
                       std::move(decode), slot});
    if (active_pumps < kMaxConcurrentDecoders) {
      active_pumps += 1u;
      std::shared_ptr<Impl> self = shared_from_this();
      dispatch_group_t group = drain_group;
      dispatch_group_enter(group);
      dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        self->pump();
        dispatch_group_leave(group);
      });
    }
    return nil;
  }

  static void deliver_async(std::vector<Callback> callbacks, NvePlatformImage * _Nullable image) {
    if (callbacks.empty()) return;
    dispatch_async(dispatch_get_main_queue(), ^{
      for (Callback cb : callbacks) {
        if (cb != nil) cb(image);
      }
    });
  }

  std::vector<Callback> take_waiters_locked(const Job &job) {
    if (auto it = in_flight.find(job.inflight_key); it != in_flight.end() && it->second == job.waiters) {
      in_flight.erase(it);
    }
    return std::move(job.waiters->callbacks);
  }

  void pump() {
    for (;;) {
      Job job;
      {
        std::lock_guard<std::mutex> lock(mu);
        if (jobs.empty() || destroyed) {
          active_pumps -= 1u;
          return;
        }
        job = std::move(jobs.back());
        jobs.pop_back();
      }
      if (decode_gate) decode_gate();
      const bool fenced = [&] {
        std::lock_guard<std::mutex> lock(mu);
        return generation != job.gen;
      }();
      DecodedAppleImage decoded = fenced ? DecodedAppleImage{} : job.decode(job.explicit_bucket);
      const uint64_t now_ms = steady_now_ms();
      if (!fenced && decoded.image != nil) {
        deliver_to_cache(job.src_key, job.bucket, job.cache_gen, decoded, now_ms);
      } else if (!fenced && cache != nullptr) {
        nve_image_cache_cancel(cache, reinterpret_cast<const uint8_t *>(job.src_key.data()),
                               job.src_key.size(), job.bucket, job.cache_gen);
      }
      std::vector<Callback> callbacks;
      std::vector<Callback> retry;
      bool current = false;
      {
        std::lock_guard<std::mutex> lock(mu);
        callbacks = take_waiters_locked(job);
        current = !destroyed && generation == job.gen;
        const size_t wake = jobs.empty() ? deferred.size()
                                         : std::min(deferred.size(), kMaxPendingDecodeJobs - jobs.size());
        for (size_t i = 0; i < wake; ++i) {
          retry.push_back(deferred.back());
          deferred.pop_back();
        }
      }
      if (!current) {
        deliver_async(std::move(callbacks), nil);
      } else if (decoded.image != nil) {
        deliver_async(std::move(callbacks), decoded.image);
      }
      deliver_async(std::move(retry), nil);
    }
  }

  void trim(MemoryPressureLevel level) noexcept {
    if (cache != nullptr) {
      nve_image_cache_trim(cache, static_cast<uint8_t>(level));
    }
    if (level == MemoryPressureLevel::Critical) {
      std::lock_guard<std::mutex> lock(mu);
      generation += 1u;
    }
  }

  void purge_locked() {
    generation += 1u;
    if (cache != nullptr) {
      nve_image_cache_trim(cache, 3u);
    }
  }
};

namespace {

/// Every live cache, so OS memory pressure reaches per-reconciler caches too (not just the shared one).
std::mutex &registry_mutex() {
  static std::mutex mu;
  return mu;
}

std::vector<std::weak_ptr<AppleImageCache::Impl>> &registry() {
  static auto *caches = new std::vector<std::weak_ptr<AppleImageCache::Impl>>();
  return *caches;
}

}  // namespace

AppleImageCache::AppleImageCache(size_t max_entries, size_t max_bytes, std::function<void()> decode_gate)
    : impl_(std::make_shared<Impl>(max_entries, max_bytes, std::move(decode_gate))) {
  std::lock_guard<std::mutex> lock(registry_mutex());
  auto &caches = registry();
  std::erase_if(caches, [](const auto &weak) { return weak.expired(); });
  caches.push_back(impl_);
}

AppleImageCache::~AppleImageCache() {
  // Never blocks: running pumps hold their own `shared_ptr<Impl>` and exit after their current job.
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->destroyed = true;
  impl_->jobs.clear();
  impl_->in_flight.clear();
  impl_->deferred.clear();
}

void trim_all_image_caches(MemoryPressureLevel level) noexcept {
  std::vector<std::shared_ptr<AppleImageCache::Impl>> live;
  {
    std::lock_guard<std::mutex> lock(registry_mutex());
    for (const auto &weak : registry()) {
      if (auto cache = weak.lock()) live.push_back(std::move(cache));
    }
  }
  for (const auto &impl : live) impl->trim(level);
}

size_t live_image_cache_count() noexcept {
  std::lock_guard<std::mutex> lock(registry_mutex());
  return static_cast<size_t>(std::count_if(registry().begin(), registry().end(),
                                            [](const auto &weak) { return !weak.expired(); }));
}

NvePlatformImage * _Nullable AppleImageCache::image_for_source(std::string_view src) {
  return lookup_or_load_source(src, CGSizeZero, ImageResizeMode::Center, false, nil);
}

NvePlatformImage * _Nullable AppleImageCache::lookup_or_load_source(
    std::string_view src,
    CGSize target_size_px,
    ImageResizeMode mode,
    bool async_allowed,
    void (^ _Nullable on_ready)(NvePlatformImage * _Nullable image)) {
  if (src.empty()) return nil;
  std::string src_key(src);
  return impl_->lookup_or_load(
      src_key, target_size_px, mode, async_allowed && !is_tiny_inline_source(src), on_ready,
      [src_key, target_size_px, mode](std::optional<uint16_t> bucket) {
        return decode_apple_source(src_key, target_size_px, mode, bucket);
      });
}

NvePlatformImage * _Nullable AppleImageCache::lookup_or_load_encoded(
    std::string_view key,
    NSData * _Nullable data,
    CGSize target_size_px,
    ImageResizeMode mode,
    bool async_allowed,
    void (^ _Nullable on_ready)(NvePlatformImage * _Nullable image)) {
  if (key.empty() || data == nil || data.length == 0u) return nil;
  NSData *data_copy = [data copy];
  std::string src_key(key);
  // In-memory bytes reveal their natural size from the header for free, so even the first request
  // uses the exact aspect-aware bucket the decoder inserts.
  const bool dims_known = [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    return impl_->dimensions.count(src_key) != 0u;
  }();
  if (!dims_known) {
    const CGSize natural = encoded_natural_size(data_copy);
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->record_dimensions_locked(src_key, natural);
  }
  return impl_->lookup_or_load(
      src_key, target_size_px, mode, async_allowed && !is_tiny_encoded(data_copy), on_ready,
      [data_copy, target_size_px, mode](std::optional<uint16_t> bucket) {
        return decode_apple_data(data_copy, target_size_px, mode, bucket);
      });
}

void AppleImageCache::trim_memory(MemoryPressureLevel level) noexcept {
  impl_->trim(level);
}

void AppleImageCache::clear() noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->purge_locked();
  impl_->dimensions.clear();
  impl_->dimension_order.clear();
}

void AppleImageCache::drain() noexcept {
  dispatch_group_wait(impl_->drain_group, DISPATCH_TIME_FOREVER);
}

size_t AppleImageCache::size() const noexcept {
  return impl_->entry_count.load(std::memory_order_relaxed);
}

size_t AppleImageCache::total_bytes() const noexcept {
  return impl_->total_bytes.load(std::memory_order_relaxed);
}

size_t AppleImageCache::capacity() const noexcept {
  return impl_->capacity;
}

size_t AppleImageCache::max_bytes() const noexcept {
  return impl_->max_bytes;
}

uint64_t AppleImageCache::generation() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->generation;
}

NvePlatformImage * _Nullable issue_image_request(std::shared_ptr<const ImageRequest> request, ImageSink _Nonnull sink) {
  ImageSink retained = [sink copy];
  void (^on_ready)(NvePlatformImage * _Nullable) = ^(NvePlatformImage * _Nullable image) {
    if (image != nil) {
      retained(image);
      return;
    }
    if (!retained(nil)) return;  // "request again", but the view moved on
    NvePlatformImage *immediate = issue_image_request(request, retained);
    if (immediate != nil) retained(immediate);
  };
  if (request->encoded != nil) {
    const std::shared_ptr<AppleImageCache> cache = request->encoded_cache.lock();
    if (!cache) return nil;  // the owning reconciler is gone
    return cache->lookup_or_load_encoded(
        request->encoded_key, request->encoded, request->target_px, request->fit, true, on_ready);
  }
  return shared_image_cache().lookup_or_load_source(request->url, request->target_px, request->fit, true, on_ready);
}

AppleImageCache &shared_image_cache() {
  static AppleImageCache *kShared = new AppleImageCache(128u, kDefaultAppleImageCacheBytes);
  return *kShared;
}

} // namespace nve::apple
