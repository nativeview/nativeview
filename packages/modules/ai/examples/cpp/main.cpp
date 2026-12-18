// Compiled C++20 quickstart example for AiClient.

#include <nv/ai/AiHybridSpec.generated.hpp>
#include <nv/host/service_transport.hpp>

#include <cassert>
#include <cstdio>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

using nv::hybrid::AiAvailability;
using nv::hybrid::AiCapabilities;
using nv::hybrid::AiClient;
using nv::hybrid::AiGenerationRequest;
using nv::hybrid::AiGenerationResponse;
using nv::hybrid::AiLocality;
using nv::hybrid::AiMessage;
using nv::hybrid::AiMessageRole;
using nv::hybrid::AiProvider;
using nv::hybrid::SmartReplyEntry;
using nv::hybrid::SmartReplyRequest;
using nv::hybrid::SmartReplySuggestion;

class DemoAiProvider final : public AiProvider {
 public:
  AiAvailability availability(NvSurfaceToken) override { return AiAvailability::Available; }

  AiCapabilities capabilities(NvSurfaceToken) override {
    return AiCapabilities{true, false, true, true, false, "demo-ai"};
  }

  void generateText(NvSurfaceToken,
                    uint64_t,
                    const AiGenerationRequest& req,
                    std::function<void(int32_t, AiGenerationResponse)> on_done) override {
    const std::string prompt = req.messages.empty() ? "" : req.messages.back().content;
    on_done(NV_MOD_OK, AiGenerationResponse{"Summary: " + prompt, "demo-ai", "stop"});
  }

  void suggestReplies(
      NvSurfaceToken,
      uint64_t,
      const SmartReplyRequest&,
      std::function<void(int32_t, std::vector<SmartReplySuggestion>)> on_done) override {
    on_done(NV_MOD_OK, {SmartReplySuggestion{"Sounds good!", 0.9f}});
  }
};

}  // namespace

int main() {
  auto provider = std::make_shared<DemoAiProvider>();
  nv::host::ServiceRegistry::register_provider(AiClient::kServiceId, provider);

  std::string output;
  // #region quickstart
  AiClient ai;

  auto avail = ai.availability();
  if (!avail || *avail != AiAvailability::Available) return 1;

  AiGenerationRequest req{};
  req.systemPrompt = "Be concise.";
  req.messages.push_back(AiMessage{AiMessageRole::User, "Summarize release notes", std::nullopt, std::nullopt});
  req.locality = AiLocality::PreferLocal;

  (void)ai.generate_text(req, [&](auto res) {
    if (res) output = res->text;
  });
  // #endregion quickstart

  assert(output == "Summary: Summarize release notes");
  nv::host::ServiceRegistry::clear();
  std::printf("C++ AiClient example passed: output=%s\n", output.c_str());
  return 0;
}
