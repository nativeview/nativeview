#include <nv/lottie/LottieHybridSpec.generated.hpp>
#include <nv/lottie/player.hpp>

#include <cassert>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

uint32_t f32_bits(float f) noexcept {
  uint32_t u = 0;
  std::memcpy(&u, &f, sizeof(uint32_t));
  return u;
}

std::vector<uint8_t> make_sample_flat_asset() {
  std::vector<uint32_t> words;
  words.reserve(NV_LOTTIE_HEADER_WORDS + NV_LOTTIE_COMP_WORDS + NV_LOTTIE_LAYER_WORDS);
  // Header (20 words): 128x128 @ 60 fps, frames [0, 60]
  words.push_back(NV_LOTTIE_ASSET_MAGIC);
  words.push_back(NV_LOTTIE_ASSET_VERSION);
  words.push_back(0x12345678u);
  words.push_back(0x9ABCDEF0u);
  words.push_back(f32_bits(128.0f));
  words.push_back(f32_bits(128.0f));
  words.push_back(f32_bits(60.0f));
  words.push_back(f32_bits(0.0f));
  words.push_back(f32_bits(60.0f));
  words.push_back(1u);  // layer_count
  words.push_back(0u);  // shape_count
  words.push_back(0u);  // track_count
  words.push_back(0u);  // keyframe_count
  words.push_back(0u);  // path_kf_count
  words.push_back(1u);  // comp_count
  words.push_back(0u);  // marker_count
  words.push_back(0u);  // slot_count
  words.push_back(0u);  // gradient_count
  words.push_back(0u);  // dash_count
  words.push_back(0u);  // float_count
  // Comp 0 (2 words)
  words.push_back(0u);
  words.push_back(1u);
  // Layer 0 (18 words): solid layer
  words.push_back(NV_LOTTIE_LAYER_SOLID);
  words.push_back(NV_LOTTIE_NONE_INDEX);
  words.push_back(f32_bits(0.0f));
  words.push_back(f32_bits(60.0f));
  words.push_back(f32_bits(0.0f));
  words.push_back(NV_LOTTIE_NONE_INDEX);
  words.push_back(NV_LOTTIE_NONE_INDEX);
  words.push_back(NV_LOTTIE_NONE_INDEX);
  words.push_back(NV_LOTTIE_NONE_INDEX);
  words.push_back(NV_LOTTIE_NONE_INDEX);
  words.push_back(0u);
  words.push_back(0xFF4488FFu);
  words.push_back(f32_bits(128.0f));
  words.push_back(f32_bits(128.0f));
  words.push_back(f32_bits(1.0f));
  words.push_back(0u);
  words.push_back(0u);
  words.push_back(NV_LOTTIE_NONE_INDEX);

  std::vector<uint8_t> bytes(words.size() * 4u);
  std::memcpy(bytes.data(), words.data(), bytes.size());
  return bytes;
}

class LocalLottieTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_LOTTIE_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    if (method_id == NV_MOD_LOTTIE_METHOD_PARSE_JSON ||
        method_id == NV_MOD_LOTTIE_METHOD_PARSE_JSON_BYTES) {
      if (request.empty()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_CODEC, "empty lottie json"));
      }
      return make_sample_flat_asset();
    }
    if (method_id == NV_MOD_LOTTIE_METHOD_INSPECT_ASSET) {
      if (request.size() < NV_LOTTIE_HEADER_WORDS * 4u || (request.size() & 3u) != 0u) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_CODEC, "invalid asset"));
      }
      std::vector<uint32_t> words(request.size() / 4u);
      std::memcpy(words.data(), request.data(), request.size());
      nv::lottie_cxx::LottieHeader h{};
      if (!nv::lottie_cxx::parse_header(words, h)) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_CODEC, "bad lottie header"));
      }
      nv::hybrid::LottieAssetInfo info{};
      info.hashLo = static_cast<uint32_t>(h.content_hash & 0xFFFFFFFFu);
      info.hashHi = static_cast<uint32_t>(h.content_hash >> 32);
      info.width = h.width;
      info.height = h.height;
      info.fps = h.fps;
      info.inFrame = h.in_frame;
      info.outFrame = h.out_frame;
      info.durationSecs = (h.out_frame - h.in_frame) / h.fps;
      info.layerCount = h.layer_count;
      info.shapeCount = h.shape_count;
      info.compCount = h.comp_count;
      info.wordCount = static_cast<uint32_t>(words.size());
      nv::hybrid::WireWriter w;
      info.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_LOTTIE_METHOD_VALIDATE_ASSET) {
      bool ok = false;
      if (request.size() >= NV_LOTTIE_HEADER_WORDS * 4u && (request.size() & 3u) == 0u) {
        std::vector<uint32_t> words(request.size() / 4u);
        std::memcpy(words.data(), request.data(), request.size());
        nv::lottie_cxx::LottieHeader h{};
        ok = nv::lottie_cxx::parse_header(words, h);
      }
      nv::hybrid::WireWriter w;
      w.put_bool(ok);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    return nv::host::Unexpected<nv::hybrid::DirectError>(
        nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)> on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalLottieTransport>());

  // #region quickstart
  nv::hybrid::LottieClient lottie;

  const std::string json = R"({"v":"5.7.4","fr":60,"ip":0,"op":60,"w":128,"h":128,"layers":[]})";
  const std::vector<uint8_t> asset = lottie.parse_json(json).value();
  assert(lottie.validate_asset(asset).value());

  const nv::hybrid::LottieAssetInfo info = lottie.inspect_asset(asset).value();
  assert(info.width == 128.0f && info.height == 128.0f && info.fps == 60.0f);

  nv::lottie_cxx::LottiePlayer player;
  assert(player.set_asset(asset));
  player.set_loop_mode(NV_LOTTIE_LOOP_MODE_ONCE);

  bool completed = false;
  player.set_on_complete([&] { completed = true; });

  const auto step = player.step_dt(0.05f);
  assert(step.active && !player.commands().empty());

  player.set_progress(1.0f);
  assert(!player.is_active());  // 0 Hz idle when scrubbed
  // #endregion quickstart

  (void)completed;
  std::cout << "C++ LottieClient + LottiePlayer example passed (" << asset.size() << " B flat asset)\n";
  return 0;
}
