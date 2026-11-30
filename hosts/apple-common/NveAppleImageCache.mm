#import "NveAppleImageCache.h"
#import "NveAppleImageDecoder.h"

#import <dispatch/dispatch.h>

#include <nve/generated/nve_image_cache_policy.generated.h>

#include <algorithm>
#include <cmath>
#include <deque>
#include <functional>
#include <list>
#include <mutex>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nve::apple {

namespace {

constexpr size_t kMaxPendingDecodeJobs = NVE_MAX_PENDING_DECODE_JOBS;
constexpr size_t kMaxConcurrentDecoders = 4u;
constexpr size_t kMaxDimensionEntries = 1024u;
/// Bound on callbacks waiting for queue space (stale ones belong to long-removed views).
constexpr size_t kMaxDeferred = 1024u;
/// Request-key bucket while natural dimensions are unknown: such requests share one decode.
constexpr uint16_t kUnknownDimensionsBucket = 0xFFFFu;

std::string make_cache_key(std::string_view src_key, uint16_t bucket) {
  if (bucket == 0u) {
    return std::string(src_key);
  }
  std::string out(src_key);
  out.append("#b");
  out.append(std::to_string(bucket));
  return out;
}

}  // namespace

struct AppleImageCache::Impl : std::enable_shared_from_this<AppleImageCache::Impl> {
  using Callback = void (^)(NvePlatformImage * _Nullable);
  using DecodeFn = std::function<DecodedAppleImage(std::optional<uint16_t>)>;

  struct Entry {
    std::string key;
    std::string src_key;
    uint16_t bucket = 0u;
    size_t bytes = 0u;
    bool oversized = false;
    NvePlatformImage *image = nil;
  };
  using ListType = std::list<Entry>;

  /// Callbacks waiting on one decode. Shared by the `in_flight` index (newest generation per
  /// request key) and the job itself, so a job always answers its own waiters even after a newer
  /// generation re-claimed the key.
  struct Waiters {
    uint64_t gen = 0u;
    std::vector<Callback> callbacks;
  };

  struct Job {
    std::string src_key;
    std::string inflight_key;
    uint64_t gen = 0u;
    std::optional<uint16_t> explicit_bucket;
    DecodeFn decode;
    std::shared_ptr<Waiters> waiters;
  };

  struct Lookup {
    NvePlatformImage *hit = nil;
    NvePlatformImage *placeholder = nil;
    uint64_t gen = 1u;
    uint16_t needed = 0u;
    /// Explicit decode bucket once natural dimensions are known (`0` = natural size).
    std::optional<uint16_t> explicit_bucket;
    /// In-flight dedup key: the needed bucket, or the unknown-dimensions bucket.
    std::string inflight_key;
  };

  Impl(size_t max_entries, size_t max_bytes_budget, std::function<void()> gate)
      : decode_gate(std::move(gate)),
        capacity(std::max<size_t>(1u, max_entries)),
        max_bytes(std::max<size_t>(1u, max_bytes_budget)),
        drain_group(dispatch_group_create()) {}

  std::function<void()> decode_gate;
  mutable std::mutex mu;
  size_t capacity;
  size_t max_bytes;
  size_t total_bytes = 0u;
  uint64_t generation = 1u;
  bool destroyed = false;
  ListType lru;
  std::unordered_map<std::string, ListType::iterator> index;
  std::unordered_map<std::string, std::unordered_set<uint16_t>> by_src;
  /// Bounded FIFO natural-size metadata so lookups compute the exact bucket the decoder inserts.
  std::unordered_map<std::string, CGSize> dimensions;
  std::deque<std::string> dimension_order;
  std::unordered_map<std::string, std::shared_ptr<Waiters>> in_flight;
  /// Pending jobs (newest at the back); at most `kMaxConcurrentDecoders` pumps drain it, so queued
  /// work never parks a GCD thread.
  std::deque<Job> jobs;
  /// Requests that found the queue full; one is told "request again" per finished job.
  std::deque<Callback> deferred;
  size_t active_pumps = 0u;
  dispatch_group_t drain_group;

  void erase_entry_locked(ListType::iterator it) {
    total_bytes = it->bytes <= total_bytes ? (total_bytes - it->bytes) : 0u;
    if (auto b_it = by_src.find(it->src_key); b_it != by_src.end()) {
      b_it->second.erase(it->bucket);
      if (b_it->second.empty()) by_src.erase(b_it);
    }
    index.erase(it->key);
    lru.erase(it);
  }

  /// Records natural dimensions; `CGSizeZero` marks inline bytes whose header is unreadable, so it
  /// is not re-read on every request (a later real decode still overwrites it).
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

  /// Returns `true` when `decoded` became resident (`false` when it exceeds `max_bytes`).
  bool insert_locked(const std::string &src_key, const DecodedAppleImage &decoded) {
    if (decoded.image == nil) return false;
    record_dimensions_locked(src_key, decoded.natural);
    if (decoded.bytes > max_bytes) return false;
    const uint16_t eff_bucket = decoded.is_natural ? 0u : decoded.bucket;
    std::string key = make_cache_key(src_key, eff_bucket);
    if (auto existing = index.find(key); existing != index.end()) {
      erase_entry_locked(existing->second);
    }
    while (!lru.empty() && (lru.size() >= capacity || total_bytes + decoded.bytes > max_bytes)) {
      erase_entry_locked(std::prev(lru.end()));
    }
    lru.push_front(Entry{key, src_key, eff_bucket, decoded.bytes, false, decoded.image});
    index.emplace(std::move(key), lru.begin());
    by_src[src_key].insert(eff_bucket);
    total_bytes += decoded.bytes;
    return true;
  }

  NvePlatformImage * _Nullable touch_locked(const std::string &src_key, uint16_t bucket, bool mark_oversized) {
    auto it = index.find(make_cache_key(src_key, bucket));
    if (it == index.end()) return nil;
    it->second->oversized = mark_oversized;
    lru.splice(lru.begin(), lru, it->second);
    return it->second->image;
  }

  Lookup lookup_locked(const std::string &src_key, CGSize target_px, ImageResizeMode mode) {
    Lookup res{};
    res.gen = generation;
    if (auto dims = dimensions.find(src_key); dims != dimensions.end() && dims->second.width > 0.0) {
      res.needed = compute_target_bucket(dims->second, target_px, mode);
      res.explicit_bucket = res.needed;
    } else if (mode != ImageResizeMode::Center && target_px.width > 0.0 && target_px.height > 0.0) {
      const double edge = std::ceil(std::max(target_px.width, target_px.height));
      res.needed = std::isfinite(edge) ? quantize_image_bucket(static_cast<uint32_t>(edge)) : 0u;
    }
    res.inflight_key = make_cache_key(src_key, res.explicit_bucket ? res.needed : kUnknownDimensionsBucket);
    auto b_it = by_src.find(src_key);
    if (b_it == by_src.end() || b_it->second.empty()) return res;
    const auto &buckets = b_it->second;
    if (buckets.count(0u) != 0u) {
      res.hit = touch_locked(src_key, 0u, false);
      return res;
    }
    if (res.needed == 0u) {
      res.placeholder = touch_locked(src_key, *std::max_element(buckets.begin(), buckets.end()), false);
      return res;
    }
    const uint32_t max_hyst = static_cast<uint32_t>(res.needed) * 2u;
    uint16_t best_hyst = 0u, best_over = 0u, best_ph = 0u;
    for (uint16_t b : buckets) {
      if (b >= res.needed && b <= max_hyst) {
        best_hyst = best_hyst == 0u ? b : std::min(best_hyst, b);
      } else if (b > max_hyst) {
        best_over = best_over == 0u ? b : std::min(best_over, b);
      } else {
        best_ph = std::max(best_ph, b);
      }
    }
    if (best_hyst != 0u) {
      res.hit = touch_locked(src_key, best_hyst, false);
    } else if (best_over != 0u) {
      // Oversized: draw it now, but decode the right size (it is evicted first under pressure).
      res.placeholder = touch_locked(src_key, best_over, true);
    } else if (best_ph != 0u) {
      res.placeholder = touch_locked(src_key, best_ph, false);
    }
    return res;
  }

  /// Shared lookup → sync decode or deduplicated bounded async enqueue for every source kind.
  NvePlatformImage * _Nullable lookup_or_load(
      const std::string &src_key, CGSize target_px, ImageResizeMode mode, bool async_allowed,
      Callback _Nullable on_ready, DecodeFn decode) {
    Lookup found;
    {
      std::lock_guard<std::mutex> lock(mu);
      found = lookup_locked(src_key, target_px, mode);
    }
    if (found.hit != nil) return found.hit;
    if (!async_allowed || on_ready == nil) {
      DecodedAppleImage decoded = decode(found.explicit_bucket);
      if (decoded.image == nil) return found.placeholder;
      std::lock_guard<std::mutex> lock(mu);
      if (generation == found.gen) insert_locked(src_key, decoded);
      return decoded.image;
    }
    std::lock_guard<std::mutex> lock(mu);
    if (destroyed) return found.placeholder;
    if (generation != found.gen) {
      // Purged between lookup and enqueue: tell the caller to ask again under the new generation.
      deliver_async({[on_ready copy]}, nil);
      return found.placeholder;
    }
    std::shared_ptr<Waiters> &slot = in_flight[found.inflight_key];
    if (slot && slot->gen >= found.gen) {
      slot->callbacks.push_back([on_ready copy]);  // already queued/decoding for this generation
      return found.placeholder;
    }
    if (jobs.size() >= kMaxPendingDecodeJobs) {
      // Retained hosts never re-request on their own: park the callback until a slot frees.
      in_flight.erase(found.inflight_key);
      if (deferred.size() >= kMaxDeferred) deferred.pop_front();
      deferred.push_back([on_ready copy]);
      return found.placeholder;
    }
    slot = std::make_shared<Waiters>(Waiters{found.gen, {[on_ready copy]}});
    jobs.push_back(Job{src_key, found.inflight_key, found.gen, found.explicit_bucket, std::move(decode), slot});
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
    return found.placeholder;
  }

  /// Invokes `callbacks` with `image` (`nil` = "request again") on the main queue.
  static void deliver_async(std::vector<Callback> callbacks, NvePlatformImage * _Nullable image) {
    if (callbacks.empty()) return;
    dispatch_async(dispatch_get_main_queue(), ^{
      for (Callback cb : callbacks) {
        if (cb != nil) cb(image);
      }
    });
  }

  /// Detaches `job`'s waiters (and its `in_flight` entry when it still owns the key).
  std::vector<Callback> take_waiters_locked(const Job &job) {
    if (auto it = in_flight.find(job.inflight_key); it != in_flight.end() && it->second == job.waiters) {
      in_flight.erase(it);
    }
    return std::move(job.waiters->callbacks);
  }

  /// Drains `jobs` newest-first (LIFO: newly visible images preempt scrolled-past ones). Every
  /// waiter is answered: a current-generation decode is delivered even when too large to cache
  /// (residency is optional), a fenced job says "request again" (`nil`), a failed decode says
  /// nothing (a broken image stays empty instead of looping).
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
      std::vector<Callback> callbacks;
      std::vector<Callback> retry;
      bool current = false;
      {
        std::lock_guard<std::mutex> lock(mu);
        callbacks = take_waiters_locked(job);
        current = !destroyed && generation == job.gen;
        if (current) insert_locked(job.src_key, decoded);
        // Drain parked requests against free capacity (all of them once the queue is empty): a
        // woken request that does not re-queue (moved-on view, cache hit, joined decode) never
        // strands the ones parked behind it.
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

  void trim_to_bytes_locked(size_t target_bytes) {
    // Pass 1: evict oversized buckets from LRU tail first.
    for (auto it = lru.end(); total_bytes > target_bytes && it != lru.begin();) {
      --it;
      if (it->oversized) {
        auto victim = it++;
        erase_entry_locked(victim);
      }
    }
    // Pass 2: normal LRU tail eviction.
    while (total_bytes > target_bytes && !lru.empty()) {
      erase_entry_locked(std::prev(lru.end()));
    }
  }

  void trim(MemoryPressureLevel level) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    switch (level) {
      case MemoryPressureLevel::Moderate:
        trim_to_bytes_locked(max_bytes / 2u);
        break;
      case MemoryPressureLevel::Background:
#if TARGET_OS_OSX
        trim_to_bytes_locked(max_bytes / 4u);
#else
        trim_to_bytes_locked(0u);
#endif
        break;
      case MemoryPressureLevel::Critical:
        purge_locked();
        break;
    }
  }

  void purge_locked() {
    generation += 1u;
    index.clear();
    by_src.clear();
    lru.clear();
    total_bytes = 0u;
    // Queued jobs of older generations skip decoding in `pump` and answer "request again";
    // `in_flight` ownership is generation-checked, so post-purge requests re-queue at once.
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
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->lru.size();
}

size_t AppleImageCache::total_bytes() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->total_bytes;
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
