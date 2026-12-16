#pragma once

#include <nv/ai/AiHybridSpec.generated.hpp>

#include <functional>
#include <mutex>
#include <string>
#include <utility>
#include <vector>

namespace nv::ai {

/// Pluggable C++ Direct-FFI AI host implementing `nv::hybrid::HybridAiHost` for Windows, Linux,
/// and macOS C++ hosts.
///
/// Desktop shells or embedders can register callbacks for `availability`, `capabilities`,
/// `generateText`, `suggestReplies`, and `cancel`. When no callbacks are installed, the host
/// reports `AiAvailability::Unavailable` and settles generation/smart-reply requests with
/// `NV_MOD_UNSUPPORTED` so `AiRouter` falls through cleanly.
class CallbackAiHost final : public nv::hybrid::HybridAiHost {
 public:
  using AvailabilityFn = std::function<nv::hybrid::AiAvailability(NvSurfaceToken)>;
  using CapabilitiesFn = std::function<nv::hybrid::AiCapabilities(NvSurfaceToken)>;
  using GenerateFn = std::function<void(
      NvSurfaceToken,
      uint64_t,
      const nv::hybrid::AiGenerationRequest&,
      std::function<void(int32_t, nv::hybrid::AiGenerationResponse)>)>;
  using SuggestRepliesFn = std::function<void(
      NvSurfaceToken,
      uint64_t,
      const nv::hybrid::SmartReplyRequest&,
      std::function<void(int32_t, std::vector<nv::hybrid::SmartReplySuggestion>)>)>;
  using CancelFn = std::function<void(NvSurfaceToken, uint64_t)>;

  CallbackAiHost() = default;

  void set_availability_callback(AvailabilityFn fn) {
    std::lock_guard<std::mutex> lock(mu_);
    availability_fn_ = std::move(fn);
  }

  void set_capabilities_callback(CapabilitiesFn fn) {
    std::lock_guard<std::mutex> lock(mu_);
    capabilities_fn_ = std::move(fn);
  }

  void set_generate_callback(GenerateFn fn) {
    std::lock_guard<std::mutex> lock(mu_);
    generate_fn_ = std::move(fn);
  }

  void set_suggest_replies_callback(SuggestRepliesFn fn) {
    std::lock_guard<std::mutex> lock(mu_);
    suggest_replies_fn_ = std::move(fn);
  }

  void set_cancel_callback(CancelFn fn) {
    std::lock_guard<std::mutex> lock(mu_);
    cancel_fn_ = std::move(fn);
  }

  nv::hybrid::AiAvailability availability(NvSurfaceToken surface) override {
    AvailabilityFn fn;
    {
      std::lock_guard<std::mutex> lock(mu_);
      fn = availability_fn_;
    }
    if (fn) {
      return fn(surface);
    }
    return nv::hybrid::AiAvailability::Unavailable;
  }

  nv::hybrid::AiCapabilities capabilities(NvSurfaceToken surface) override {
    CapabilitiesFn fn;
    {
      std::lock_guard<std::mutex> lock(mu_);
      fn = capabilities_fn_;
    }
    if (fn) {
      return fn(surface);
    }
    nv::hybrid::AiCapabilities caps{};
    caps.onDevice = false;
    caps.supportsRemote = false;
    caps.supportsTextGeneration = false;
    caps.supportsSmartReply = false;
    caps.supportsStreaming = false;
    caps.backendName = "cxx-callback-ai";
    return caps;
  }

  void generateText(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::AiGenerationRequest& request,
      std::function<void(int32_t, nv::hybrid::AiGenerationResponse)> on_done) override {
    GenerateFn fn;
    {
      std::lock_guard<std::mutex> lock(mu_);
      fn = generate_fn_;
    }
    if (fn) {
      fn(surface, request_id, request, std::move(on_done));
      return;
    }
    on_done(NV_MOD_UNSUPPORTED, nv::hybrid::AiGenerationResponse{});
  }

  void suggestReplies(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::SmartReplyRequest& request,
      std::function<void(int32_t, std::vector<nv::hybrid::SmartReplySuggestion>)> on_done)
      override {
    SuggestRepliesFn fn;
    {
      std::lock_guard<std::mutex> lock(mu_);
      fn = suggest_replies_fn_;
    }
    if (fn) {
      fn(surface, request_id, request, std::move(on_done));
      return;
    }
    on_done(NV_MOD_UNSUPPORTED, {});
  }

  void cancel(NvSurfaceToken surface, uint64_t request_id) override {
    CancelFn fn;
    {
      std::lock_guard<std::mutex> lock(mu_);
      fn = cancel_fn_;
    }
    if (fn) {
      fn(surface, request_id);
    }
  }

 private:
  std::mutex mu_;
  AvailabilityFn availability_fn_;
  CapabilitiesFn capabilities_fn_;
  GenerateFn generate_fn_;
  SuggestRepliesFn suggest_replies_fn_;
  CancelFn cancel_fn_;
};

}  // namespace nv::ai
