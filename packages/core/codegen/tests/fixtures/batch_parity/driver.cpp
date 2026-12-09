
#include <cstdio>
#include <map>
#include <string>
#include <vector>
#include "BatchServicesHybridSpec.generated.hpp"

static void print_hex(const char* key, std::span<const uint8_t> b) {
  std::printf("%s=", key);
  for (uint8_t x : b) std::printf("%02x", static_cast<unsigned>(x));
  std::printf("\n");
}

struct Vault final : nv::hybrid::HybridNoteVaultHost {
  std::map<std::string, std::string> m;
  void putNote(NvSurfaceToken, std::string_view k, std::string_view v) override {
    m[std::string(k)] = std::string(v);
  }
  std::optional<std::string> getNote(NvSurfaceToken, std::string_view k) override {
    auto it = m.find(std::string(k));
    return it == m.end() ? std::nullopt : std::optional<std::string>(it->second);
  }
  bool deleteNote(NvSurfaceToken, std::string_view k) override {
    return m.erase(std::string(k)) > 0;
  }
  nv::hybrid::BatchRecord echoRecord(NvSurfaceToken, const nv::hybrid::BatchRecord& rec) override {
    return rec;
  }
  void flushSync(NvSurfaceToken) override {}
  void syncRemote(NvSurfaceToken, uint64_t, std::string_view, std::function<void(int32_t, uint32_t)> done) override {
    done(NV_MOD_OK, 0u);
  }
};

int main() {
  nv::hybrid::DesktopMenuBatch mb;
  mb.createSubmenu(0u, 10u, "File")
    .addItem(10u, 11u, nv::hybrid::MenuItemKind::Checkable, "Save ✓")
    .setItemChecked(11u, true)
    .setRect(10u, nv::hybrid::MenuRect{{1.0f, 2.5f, 100.0f, 200.0f}, 7u});

  nv::hybrid::BatchRecord rec{"rec", {10u, 20u, 30u}, std::string("hi 🌍"), {1u, 2u, 3u, 4u}};
  nv::hybrid::NoteVaultBatch vb;
  vb.putNote("k1", "val1");
  (void)vb.getNote("k1");
  (void)vb.deleteNote("missing");
  (void)vb.echoRecord(rec);

  nv::hybrid::BatchKvBatch kb;
  const uint8_t dead[2] = {0xDEu, 0xADu};
  kb.put("a", dead);
  (void)kb.get("a");
  (void)kb.incCounter(5u);
  (void)kb.sumVec(std::vector<uint32_t>{1u, 2u, 3u}, std::array<uint16_t, 4>{10u, 20u, 30u, 40u});
  (void)kb.echoRecord(rec);

  Vault vault;
  nv::hybrid::NoteVaultHostRegistration reg(vault);
  nv::host::BytesSinkCollector ok_sink;
  nv::host::BytesSinkCollector err_sink;
  uint32_t fop = 0;
  const auto vb_bytes = vb.batchBytes();
  const int32_t rc = reg.ops()->submit_batch(
      reg.ops()->host_ctx, NvSurfaceToken{0u, 0u}, vb_bytes.data(), vb_bytes.size(), &fop,
      &nv::host::BytesSinkCollector::callback, &ok_sink,
      &nv::host::BytesSinkCollector::callback, &err_sink);
  if (rc != NV_MOD_OK) return 1;

  print_hex("MENU_REQ", mb.batchBytes());
  print_hex("VAULT_REQ", vb.batchBytes());
  print_hex("KV_REQ", kb.batchBytes());
  print_hex("VAULT_REP", ok_sink.bytes());
  return 0;
}
