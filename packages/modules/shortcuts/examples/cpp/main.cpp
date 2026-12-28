#include <nv/shortcuts/ShortcutsHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

class LocalShortcutsTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_SHORTCUTS_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_SHORTCUTS_METHOD_PUSH_SCOPE) {
      nv::hybrid::WireReader r(request);
      (void)r.read_i32();
      (void)r.read_bool();
      (void)r.read_bool();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      w.put_u32(++next_scope_);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_SHORTCUTS_METHOD_REGISTER) {
      nv::hybrid::WireReader r(request);
      (void)r.read_u32();
      auto spec = nv::hybrid::ShortcutSpec::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const uint32_t id = ++next_binding_;
      bindings_.emplace_back(id, std::move(spec));
      w.put_u32(id);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_SHORTCUTS_METHOD_FORMAT_HINT) {
      nv::hybrid::WireReader r(request);
      (void)nv::hybrid::ShortcutSpec::decode_wire(r);
      const auto platform = static_cast<nv::hybrid::PlatformKeyStyle>(r.read_u32());
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      std::string out = (platform == nv::hybrid::PlatformKeyStyle::Apple) ? "\xE2\x8C\x98K" : "Ctrl+K";
      return std::vector<uint8_t>(out.begin(), out.end());
    }
    if (method_id == NV_MOD_SHORTCUTS_METHOD_RESOLVE) {
      nv::hybrid::WireReader r(request);
      auto inp = nv::hybrid::ShortcutInput::decode_wire(r);
      (void)r.read_u32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      uint32_t matched = 0;
      for (const auto& [id, spec] : bindings_) {
        if (std::holds_alternative<nv::hybrid::KeyTrigger::Physical>(spec.trigger.value) &&
            inp.code == "KeyK" && inp.meta) {
          matched = id;
        }
      }
      w.put_bool(matched != 0);
      if (matched != 0) w.put_u32(matched);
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
  uint32_t next_scope_ = 0;
  uint32_t next_binding_ = 0;
  std::vector<std::pair<uint32_t, nv::hybrid::ShortcutSpec>> bindings_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalShortcutsTransport>());

  // #region quickstart
  nv::hybrid::ShortcutsClient shortcuts;

  auto scope = shortcuts.push_scope(0, true, false);
  assert(scope.has_value());

  nv::hybrid::ShortcutSpec cmd_k{
      1u,  // PRIMARY
      nv::hybrid::KeyTrigger{nv::hybrid::KeyTrigger::Physical{nv::hybrid::PhysicalKeyCode::KeyK}},
      nv::hybrid::ShortcutInputPolicy::AllowInTextInput,
      nv::hybrid::ShortcutControlPolicy::BlockOnInteractiveControl,
      true,
      false,
  };
  auto binding_id = shortcuts.register_(*scope, cmd_k);
  assert(binding_id.has_value());

  auto hint = shortcuts.format_hint(cmd_k, nv::hybrid::PlatformKeyStyle::Apple);
  assert(hint.has_value() && *hint == "\xE2\x8C\x98K");

  nv::hybrid::ShortcutInput input{};
  input.key = "k";
  input.code = "KeyK";
  input.meta = true;
  input.inTextInput = true;
  auto matched = shortcuts.resolve(input, nv::hybrid::PlatformKeyStyle::Apple);
  assert(matched.has_value() && *matched == *binding_id);
  // #endregion quickstart

  std::cout << "C++ ShortcutsClient example passed: " << *hint << "\n";
  return 0;
}
