#include <nv/i18n/I18nHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <string>
#include <unordered_map>
#include <variant>
#include <vector>

namespace {

class LocalI18nTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_I18N_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_I18N_METHOD_CREATE_TRANSLATOR) {
      nv::hybrid::WireReader r(request);
      (void)r.read_str();
      (void)r.read_str();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const uint64_t id = next_id_++;
      translators_.emplace(id, true);
      w.put_u64(id);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_I18N_METHOD_DESTROY_TRANSLATOR) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      if (!r.ok() || !r.require_end() || translators_.erase(id) == 0u) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "bad handle"));
      }
      return std::vector<uint8_t>{};
    }
    if (method_id == NV_MOD_I18N_METHOD_INSERT_MESSAGES) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      (void)r.read_str();
      const uint32_t n = r.read_u32();
      for (uint32_t i = 0; i < n; ++i) (void)nv::hybrid::MessageEntry::decode_wire(r);
      if (!r.ok() || !r.require_end() || !translators_.contains(id)) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "bad handle"));
      }
      return std::vector<uint8_t>{};
    }
    if (method_id == NV_MOD_I18N_METHOD_TRANSLATE) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      (void)r.read_str();
      const uint32_t n = r.read_u32();
      std::string user;
      int64_t count = 0;
      for (uint32_t i = 0; i < n; ++i) {
        auto arg = nv::hybrid::MessageArg::decode_wire(r);
        if (const auto* t = std::get_if<nv::hybrid::MessageArg::Text>(&arg.value)) {
          if (t->name == "user") user = t->value;
        } else if (const auto* iv = std::get_if<nv::hybrid::MessageArg::Integer>(&arg.value)) {
          if (iv->name == "count") count = iv->value;
        }
      }
      if (!r.ok() || !r.require_end() || !translators_.contains(id)) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "bad handle"));
      }
      const std::string out = "Hi " + user + ", " + std::to_string(count) + " items";
      return std::vector<uint8_t>(out.begin(), out.end());
    }
    if (method_id == NV_MOD_I18N_METHOD_PLURAL_CATEGORY_INT) {
      nv::hybrid::WireReader r(request);
      (void)r.read_str();
      (void)r.read_u32();
      const int64_t val = r.read_i64();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      w.put_u32(static_cast<uint32_t>(val == 1 ? nv::hybrid::PluralCategory::One : nv::hybrid::PluralCategory::Few));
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

 private:
  uint64_t next_id_ = 1u;
  std::unordered_map<uint64_t, bool> translators_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalI18nTransport>());

  // #region quickstart
  nv::hybrid::I18nClient i18n;

  auto tr = i18n.create_translator("en-US", "en-US");
  assert(tr.has_value());
  auto inserted = i18n.insert_messages(
      *tr, "en-US",
      {nv::hybrid::MessageEntry{"items", "Hi {user}, {count, plural, =0 {no items} one {# item} other {# items}}"}});
  assert(inserted.has_value());

  std::vector<nv::hybrid::MessageArg> args;
  args.push_back(nv::hybrid::MessageArg{nv::hybrid::MessageArg::Text{"user", "Ada"}});
  args.push_back(nv::hybrid::MessageArg{nv::hybrid::MessageArg::Integer{"count", 3}});
  auto text = i18n.translate(*tr, "items", args);
  assert(text.has_value() && *text == "Hi Ada, 3 items");

  auto plural = i18n.plural_category_int("pl-PL", nv::hybrid::PluralKind::Cardinal, 3);
  assert(plural.has_value() && *plural == nv::hybrid::PluralCategory::Few);
  // #endregion quickstart

  std::cout << "C++ I18nClient example passed: " << *text << "\n";
  return 0;
}
