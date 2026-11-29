#import "NveAppleImageCache.h"
#import "NveAppleImageDecoder.h"

#import <dispatch/dispatch.h>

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

constexpr size_t kMaxPendingDecodeJobs = 64u;
constexpr size_t kMaxConcurrentDecoders = 4u;
constexpr size_t kMaxDimensionEntries = 1024u;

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

  /// Newest generation queued or decoding per `(src, bucket)` plus the callbacks waiting on it. A
  /// stale pre-`Critical` worker finishing never steals or drops a newer generation's callbacks.
  struct InFlight {
    uint64_t gen = 0u;
    std::vector<Callback> callbacks;
  };

  struct Job {
    std::string src_key;
    std::string inflight_key;
    uint64_t gen = 0u;
    std::optional<uint16_t> explicit_bucket;
    DecodeFn decode;
  };

  struct Lookup {
    NvePlatformImage *hit = nil;
    NvePlatformImage *placeholder = nil;
    uint64_t gen = 1u;
    uint16_t needed = 0u;
    /// Explicit decode bucket once natural dimensions are known (`0` = natural size).
    std::optional<uint16_t> explicit_bucket;
  };

  Impl(size_t max_entries, size_t max_bytes_budget)
      : capacity(std::max<size_t>(1u, max_entries)),
        max_bytes(std::max<size_t>(1u, max_bytes_budget)),
        drain_group(dispatch_group_create()) {}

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
  std::unordered_map<std::string, InFlight> in_flight;
  /// Pending jobs (newest at the back); at most `kMaxConcurrentDecoders` pumps drain it, so queued
  /// work never parks a GCD thread.
  std::deque<Job> jobs;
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

  void record_dimensions_locked(const std::string &src_key, CGSize natural) {
    if (natural.width <= 0.0 || natural.height <= 0.0) return;
    if (dimensions.insert_or_assign(src_key, natural).second) {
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
    if (auto dims = dimensions.find(src_key); dims != dimensions.end()) {
      res.needed = compute_target_bucket(dims->second, target_px, mode);
      res.explicit_bucket = res.needed;
    } else if (mode != ImageResizeMode::Center && target_px.width > 0.0 && target_px.height > 0.0) {
      const double edge = std::ceil(std::max(target_px.width, target_px.height));
      res.needed = std::isfinite(edge) ? quantize_image_bucket(static_cast<uint32_t>(edge)) : 0u;
    }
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
      res.hit = touch_locked(src_key, best_over, true);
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
    if (destroyed || generation != found.gen) return found.placeholder;
    std::string inflight_key = make_cache_key(src_key, found.needed);
    InFlight &slot = in_flight[inflight_key];
    if (slot.gen >= found.gen) {
      slot.callbacks.push_back([on_ready copy]);  // already queued/decoding for this generation
      return found.placeholder;
    }
    slot = InFlight{found.gen, {[on_ready copy]}};
    if (jobs.size() >= kMaxPendingDecodeJobs) {
      release_locked(jobs.front());  // drop the oldest (scrolled-past) request
      jobs.pop_front();
    }
    jobs.push_back(Job{src_key, std::move(inflight_key), found.gen, found.explicit_bucket, std::move(decode)});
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

  std::vector<Callback> release_locked(const Job &job) {
    auto it = in_flight.find(job.inflight_key);
    if (it == in_flight.end() || it->second.gen != job.gen) return {};
    std::vector<Callback> callbacks = std::move(it->second.callbacks);
    in_flight.erase(it);
    return callbacks;
  }

  /// Drains `jobs` newest-first (LIFO: newly visible images preempt scrolled-past ones).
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
        if (generation != job.gen) {
          release_locked(job);
          continue;
        }
      }
      DecodedAppleImage decoded = job.decode(job.explicit_bucket);
      std::vector<Callback> callbacks;
      bool committed = false;
      {
        std::lock_guard<std::mutex> lock(mu);
        callbacks = release_locked(job);
        // Notify only when the image became resident: a fenced or over-budget result would
        // otherwise repaint, miss, and re-decode forever.
        committed = !destroyed && generation == job.gen && insert_locked(job.src_key, decoded);
      }
      if (committed && !callbacks.empty()) {
        NvePlatformImage *ready = decoded.image;
        dispatch_async(dispatch_get_main_queue(), ^{
          for (Callback cb : callbacks) {
            if (cb != nil) cb(ready);
          }
        });
      }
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

  void purge_locked() {
    generation += 1u;
    index.clear();
    by_src.clear();
    lru.clear();
    total_bytes = 0u;
    // Queued jobs of older generations are skipped by `pump`; `in_flight` ownership is generation-
    // checked, so post-purge requests re-queue even while a stale worker is still decoding.
  }
};

AppleImageCache::AppleImageCache(size_t max_entries, size_t max_bytes)
    : impl_(std::make_shared<Impl>(max_entries, max_bytes)) {}

AppleImageCache::~AppleImageCache() {
  // Never blocks: running pumps hold their own `shared_ptr<Impl>` and exit after their current job.
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->destroyed = true;
  impl_->jobs.clear();
  impl_->in_flight.clear();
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
  return impl_->lookup_or_load(
      std::string(key), target_size_px, mode, async_allowed && !is_tiny_encoded(data_copy), on_ready,
      [data_copy, target_size_px, mode](std::optional<uint16_t> bucket) {
        return decode_apple_data(data_copy, target_size_px, mode, bucket);
      });
}

void AppleImageCache::trim_memory(MemoryPressureLevel level) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  switch (level) {
    case MemoryPressureLevel::Moderate:
      impl_->trim_to_bytes_locked(impl_->max_bytes / 2u);
      break;
    case MemoryPressureLevel::Background:
#if TARGET_OS_OSX
      impl_->trim_to_bytes_locked(impl_->max_bytes / 4u);
#else
      impl_->trim_to_bytes_locked(0u);
#endif
      break;
    case MemoryPressureLevel::Critical:
      impl_->purge_locked();
      break;
  }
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

AppleImageCache &shared_image_cache() {
  static AppleImageCache *kShared = new AppleImageCache(128u, kDefaultAppleImageCacheBytes);
  return *kShared;
}

} // namespace nve::apple
