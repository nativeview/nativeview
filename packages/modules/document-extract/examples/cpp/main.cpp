#include <nv/document_extract/DocumentExtractHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

/// Minimal wire `nv::host::ServiceTransport` for standalone execution.
/// In a NativeView app, link `nv::document_extract_lib` + `nv::runtime_shared` and construct
/// `DocumentExtractClient{}`.
class LocalDocumentExtractTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_DOCUMENT_EXTRACT_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND) {
      nv::hybrid::WireReader r(request);
      const std::string_view name = r.read_str();
      (void)r.read_bytes();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const auto kind = name.ends_with(".html") ? nv::hybrid::DocumentKind::Html
                                                : nv::hybrid::DocumentKind::PlainText;
      w.put_u32(static_cast<uint32_t>(kind));
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_MIME) {
      const std::string mime = "text/html";
      return std::vector<uint8_t>(mime.begin(), mime.end());
    }
    if (method_id == NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES) {
      nv::hybrid::WireReader r(request);
      const std::string_view name = r.read_str();
      (void)r.read_bytes();
      (void)nv::hybrid::ExtractOptions::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::hybrid::ExtractedDocument doc{
          std::string(name),
          nv::hybrid::DocumentKind::Html,
          "text/html",
          "Lease Notice\nRent: 1,500 € & utilities.",
          std::nullopt,
          false,
          false,
          {},
      };
      doc.encode_wire(w);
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
  nv::host::ServiceRegistry::set_default_transport(
      std::make_shared<LocalDocumentExtractTransport>());

  // #region quickstart
  nv::hybrid::DocumentExtractClient extractor;

  const std::string raw = "<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>";
  const std::vector<uint8_t> bytes(raw.begin(), raw.end());

  auto kind = extractor.detect_kind("notice.html", bytes);
  assert(kind.has_value() && *kind == nv::hybrid::DocumentKind::Html);

  auto mime = extractor.detect_mime(*kind, "notice.html", bytes);
  assert(mime.has_value() && *mime == "text/html");

  nv::hybrid::ExtractOptions opts{32u * 1024u * 1024u, 500000u, {"en-US"}, false};
  auto doc = extractor.extract_bytes("notice.html", bytes, opts);
  assert(doc.has_value() && doc->text.find("1,500") != std::string::npos);
  assert(!doc->truncated);
  // #endregion quickstart

  std::cout << "C++ DocumentExtractClient example passed: " << doc->mime << "\n";
  return 0;
}
