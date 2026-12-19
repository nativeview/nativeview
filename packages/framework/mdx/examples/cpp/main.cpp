#include <nv/mdx/MdxHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <string>
#include <unordered_map>
#include <variant>
#include <vector>

namespace {

class LocalMdxTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_MDX_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_MDX_METHOD_COMPILE_DOCUMENT) {
      nv::hybrid::WireReader r(request);
      const std::string route(r.read_str());
      const std::string source_path(r.read_str());
      (void)r.read_str();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::hybrid::CompiledDocument doc{};
      doc.route = route;
      doc.sourcePath = source_path;
      doc.title = "Intro";
      doc.description = "Build native docs.";
      doc.toc.push_back(nv::hybrid::TocHeading{1u, "welcome", "Welcome", 5u});
      nv::hybrid::Block::Heading h{};
      h.level = 1u;
      h.id = "welcome";
      h.content.push_back(nv::hybrid::Inline{nv::hybrid::Inline::Text{"Welcome"}});
      h.text = "Welcome";
      h.line = 5u;
      doc.blocks.push_back(nv::hybrid::Block{std::move(h)});
      doc.plainText = "Welcome Build native docs.";
      doc.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MDX_METHOD_HIGHLIGHT_CODE) {
      nv::hybrid::WireReader r(request);
      (void)r.read_str();
      const std::string code(r.read_str());
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      w.put_u32(1u);
      nv::hybrid::HighlightLine line{1u, false, {nv::hybrid::HighlightSpan{nv::hybrid::MdxTokenKind::Keyword, code}}};
      line.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MDX_METHOD_SEARCH_BUILD) {
      nv::hybrid::WireReader r(request);
      const uint32_t n = r.read_u32();
      std::string route;
      for (uint32_t i = 0; i < n; ++i) {
        auto d = nv::hybrid::SearchDocInput::decode_wire(r);
        if (i == 0) route = d.route;
      }
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const uint64_t id = next_id_++;
      indexes_.emplace(id, route);
      w.put_u64(id);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MDX_METHOD_SEARCH_QUERY) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      (void)r.read_str();
      (void)r.read_u32();
      auto it = indexes_.find(id);
      if (!r.ok() || !r.require_end() || it == indexes_.end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "bad handle"));
      }
      w.put_u32(1u);
      nv::hybrid::SearchHit{it->second, "Intro", "Intro", "", "Build native docs.", 4.0f}.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MDX_METHOD_SEARCH_DESTROY) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      if (!r.ok() || !r.require_end() || indexes_.erase(id) == 0u) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "bad handle"));
      }
      return std::vector<uint8_t>{};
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

 private:
  uint64_t next_id_ = 1u;
  std::unordered_map<uint64_t, std::string> indexes_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalMdxTransport>());

  // #region quickstart
  nv::hybrid::MdxClient mdx;

  const std::string src = "---\ntitle: Intro\n---\n\n# Welcome\n\nBuild **native** docs.";
  auto doc = mdx.compile_document("/intro", "intro.mdx", src);
  assert(doc.has_value() && doc->title == "Intro");
  assert(!doc->blocks.empty() && std::holds_alternative<nv::hybrid::Block::Heading>(doc->blocks[0].value));

  auto lines = mdx.highlight_code("rust", "fn main() {}");
  assert(lines.has_value() && lines->size() == 1u);

  auto index = mdx.search_build({nv::hybrid::SearchDocInput{"/intro", "intro.mdx", src}});
  assert(index.has_value());
  auto hits = mdx.search_query(*index, "native", 5u);
  assert(hits.has_value() && !hits->empty() && (*hits)[0].route == "/intro");
  // #endregion quickstart

  std::cout << "C++ MdxClient example passed: " << doc->title << "\n";
  return 0;
}
