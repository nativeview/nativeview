
#include <cassert>
#include <cstdint>
#include <cstring>
#include <stdexcept>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#include "BatchServicesHybridSpec.generated.hpp"

extern "C" int32_t rust_drive_cpp_hosts(
    const NvModDesktopMenuHostOps* menu_ops,
    const NvModNoteVaultHostOps* vault_ops);

using namespace nv::hybrid;

class TestMenuHost final : public HybridDesktopMenuHost {
 public:
  std::unordered_set<uint32_t> ids;
  std::vector<std::string> lifecycle;
  bool fail_begin = false;
  bool fail_commit = false;
  bool throw_in_abort = false;

  void beginBatch(NvSurfaceToken) override {
    lifecycle.push_back("begin");
    if (fail_begin) throw DirectError(NV_MOD_IO_ERROR, "begin-failed");
  }
  void endBatch(NvSurfaceToken, bool committed) override {
    lifecycle.push_back(committed ? "commit" : "abort");
    if (committed && fail_commit) throw DirectError(NV_MOD_IO_ERROR, "commit-failed");
    if (!committed && throw_in_abort) throw std::runtime_error("abort-throw-must-be-swallowed");
  }
  void createSubmenu(NvSurfaceToken, uint32_t, uint32_t id, std::string_view) override {
    if (!ids.insert(id).second) throw DirectError(NV_HYBRID_MENU_ERROR_DUPLICATE_ID, "dup");
  }
  void addItem(NvSurfaceToken, uint32_t, uint32_t id, MenuItemKind, std::string_view) override {
    if (!ids.insert(id).second) throw DirectError(NV_HYBRID_MENU_ERROR_DUPLICATE_ID, "dup");
  }
  void setItemChecked(NvSurfaceToken, uint32_t id, bool) override {
    if (!ids.contains(id)) throw DirectError(NV_HYBRID_MENU_ERROR_NOT_FOUND, "missing");
  }
  void setRect(NvSurfaceToken, uint32_t, const MenuRect&) override {}
};

class TestVaultHost final : public HybridNoteVaultHost {
 public:
  std::unordered_map<std::string, std::string> map;
  std::vector<std::string> events;
  bool fail_commit = false;

  void beginBatch(NvSurfaceToken) override { events.push_back("begin"); }
  void endBatch(NvSurfaceToken, bool committed) override {
    events.push_back(committed ? "commit" : "abort");
    if (committed && fail_commit) throw DirectError(NV_MOD_IO_ERROR, "vault-commit-fail");
  }
  void putNote(NvSurfaceToken, std::string_view key, std::string_view body) override {
    if (key == "THROW_STR") throw DirectError(NV_MOD_ERR_MESSAGE, std::string(body));
    map[std::string(key)] = std::string(body);
  }
  std::optional<std::string> getNote(NvSurfaceToken, std::string_view key) override {
    auto it = map.find(std::string(key));
    if (it == map.end()) return std::nullopt;
    return it->second;
  }
  bool deleteNote(NvSurfaceToken, std::string_view key) override {
    return map.erase(std::string(key)) > 0u;
  }
  BatchRecord echoRecord(NvSurfaceToken, const BatchRecord& rec) override { return rec; }
  void flushSync(NvSurfaceToken) override {}
  void syncRemote(NvSurfaceToken, uint64_t, std::string_view, std::function<void(int32_t, uint32_t)> on_done) override {
    on_done(NV_MOD_OK, 1u);
  }
};

struct OnOkOrderTracker {
  std::vector<std::string>* events;
  int calls = 0;
  static void cb(void* ctx, const uint8_t*, size_t) noexcept {
    auto* self = static_cast<OnOkOrderTracker*>(ctx);
    ++self->calls;
    if (self->events) self->events->push_back("on_ok");
  }
};

int main() {
  // 1. C++20 -> Rust (BatchKvDirectClient::submitBatch)
  BatchKvDirectClient kv;
  BatchKvBatch kb;
  const std::vector<uint8_t> val_a = {'v', 'a', 'l', 'A'};
  kb.put("alpha", val_a);
  auto t_get = kb.get("alpha");
  auto t_inc = kb.incCounter(10u);
  auto t_sum = kb.sumVec(std::vector<uint32_t>{1u, 2u, 3u}, std::array<uint16_t, 4>{4u, 5u, 6u, 7u});
  BatchRecord rec{"cpp-rec", {10u, 20u}, std::string("note"), {1u, 2u, 3u, 4u}};
  auto t_rec = kb.echoRecord(rec);
  const auto replies = kv.submitBatch(kb);
  assert(replies.read(t_get) == std::optional<std::vector<uint8_t>>(val_a));
  assert(replies.read(t_inc) == 10u);
  assert(replies.read(t_sum) == 28u);
  const auto got_rec = replies.read(t_rec);
  assert(got_rec.label == "cpp-rec" && got_rec.tags.size() == 2u && got_rec.note == "note");

  // Post-reset WrongBatch
  kb.resetBatch();
  const auto empty_r = kv.submitBatch(kb);
  bool caught_wrong = false;
  try { (void)empty_r.read(t_get); } catch (const BatchError& e) { caught_wrong = e.is_wrong_batch(); }
  assert(caught_wrong);

  // Fail-fast InvalidArg at op 1 + Rust panic at op 1
  kb.resetBatch();
  (void)kb.incCounter(1u);
  kb.put("", val_a);
  bool caught_op1 = false;
  try { (void)kv.submitBatch(kb); } catch (const BatchError& e) {
    caught_op1 = (e.code() == NV_MOD_INVALID_ARG && e.op_index() == std::optional<uint32_t>(1u));
  }
  assert(caught_op1);

  kb.resetBatch();
  (void)kb.incCounter(1u);
  kb.put("PANIC", val_a);
  bool caught_panic = false;
  try { (void)kv.submitBatch(kb); } catch (const BatchError& e) {
    caught_panic = (e.code() == NV_MOD_INTERNAL_ERROR && e.op_index() == std::optional<uint32_t>(1u));
  }
  assert(caught_panic);

  // 2. Rust -> C++20 bidirectional E2E
  TestMenuHost menu_host;
  DesktopMenuHostRegistration menu_reg(menu_host);
  TestVaultHost vault_host;
  NoteVaultHostRegistration vault_reg(vault_host);
  assert(rust_drive_cpp_hosts(menu_reg.ops(), vault_reg.ops()) == 0);

  // 3. Patch D.2 strict 4-step lifecycle verification on C++ host thunk
  NvSurfaceToken surf{1u, 1u};
  // (a) Bad header -> beginBatch NOT called!
  menu_host.lifecycle.clear();
  uint32_t fop = 77u;
  uint8_t bad_hdr[4] = {1, 0, 0, 0};
  assert(menu_reg.ops()->submit_batch(menu_reg.ops()->host_ctx, surf, bad_hdr, 4u, &fop) == NV_MOD_CODEC);
  assert(fop == NV_DIRECT_BATCH_NO_OP_INDEX && menu_host.lifecycle.empty());

  // (b) Unaligned out_failed_op rejected without writing
  assert(menu_reg.ops()->submit_batch(menu_reg.ops()->host_ctx, surf, nullptr, 0u, reinterpret_cast<uint32_t*>(1)) == NV_MOD_INVALID_ARG);

  // (c) beginBatch throws -> endBatch NOT called
  DesktopMenuBatch mb;
  mb.setRect(1u, MenuRect{{0.f, 0.f, 1.f, 1.f}, 0u});
  menu_host.fail_begin = true;
  assert(menu_reg.ops()->submit_batch(menu_reg.ops()->host_ctx, surf, mb.batchBytes().data(), mb.batchBytes().size(), &fop) == NV_MOD_IO_ERROR);
  assert(fop == NV_DIRECT_BATCH_NO_OP_INDEX);
  assert(menu_host.lifecycle.size() == 1u && menu_host.lifecycle[0] == "begin");
  menu_host.fail_begin = false;

  // (d) Original error wins even if endBatch(false) throws!
  menu_host.lifecycle.clear();
  menu_host.throw_in_abort = true;
  DesktopMenuBatch mb_err;
  mb_err.setItemChecked(999999u, true);
  assert(menu_reg.ops()->submit_batch(menu_reg.ops()->host_ctx, surf, mb_err.batchBytes().data(), mb_err.batchBytes().size(), &fop) == NV_HYBRID_MENU_ERROR_NOT_FOUND);
  assert(fop == 0u && menu_host.lifecycle.size() == 2u && menu_host.lifecycle[1] == "abort");
  menu_host.throw_in_abort = false;

  // (e) endBatch(true) runs STRICTLY BEFORE on_ok; if endBatch(true) throws, on_ok is NEVER called!
  NoteVaultBatch vb;
  (void)vb.getNote("k1");
  vault_host.events.clear();
  OnOkOrderTracker tracker{&vault_host.events, 0};
  assert(vault_reg.ops()->submit_batch(
      vault_reg.ops()->host_ctx, surf, vb.batchBytes().data(), vb.batchBytes().size(),
      &fop, &OnOkOrderTracker::cb, &tracker, nullptr, nullptr) == NV_MOD_OK);
  assert(tracker.calls == 1 && vault_host.events.size() == 3u);
  assert(vault_host.events[0] == "begin" && vault_host.events[1] == "commit" && vault_host.events[2] == "on_ok");

  vault_host.events.clear();
  vault_host.fail_commit = true;
  tracker.calls = 0;
  assert(vault_reg.ops()->submit_batch(
      vault_reg.ops()->host_ctx, surf, vb.batchBytes().data(), vb.batchBytes().size(),
      &fop, &OnOkOrderTracker::cb, &tracker, nullptr, nullptr) == NV_MOD_IO_ERROR);
  assert(fop == NV_DIRECT_BATCH_NO_OP_INDEX && tracker.calls == 0);
  vault_host.fail_commit = false;

  // (f) Truncation at every byte offset + Vec OOM DoS probe under ASan/UBSan
  NoteVaultBatch vb_rec;
  (void)vb_rec.echoRecord(rec);
  const auto valid_v = vb_rec.batchBytes();
  for (size_t cut = 1u; cut < valid_v.size(); ++cut) {
    tracker.calls = 0;
    const int32_t rc = vault_reg.ops()->submit_batch(
        vault_reg.ops()->host_ctx, surf, valid_v.data(), cut,
        &fop, &OnOkOrderTracker::cb, &tracker, nullptr, nullptr);
    assert(rc == NV_MOD_CODEC && tracker.calls == 0);
  }
  // Lying Vec len = 65536 inside truncated BatchRecord (op 0) -> Codec, 0 OOM!
  WireWriter dos;
  nv::host::write_batch_header(dos, 1u, NV_MOD_NOTE_VAULT_SCHEMA_HASH);
  dos.put_u16(4u);       // echo_record
  dos.put_str("dos");
  dos.put_u32(65536u);   // lying tags Vec length with 0 remaining bytes!
  tracker.calls = 0;
  assert(vault_reg.ops()->submit_batch(
      vault_reg.ops()->host_ctx, surf, dos.bytes().data(), dos.bytes().size(),
      &fop, &OnOkOrderTracker::cb, &tracker, nullptr, nullptr) == NV_MOD_CODEC);
  assert(fop == 0u && tracker.calls == 0);

  // (g) C++20 wire_to_direct_note_vault with NV_DIRECT_METHOD_SUBMIT_BATCH
  struct WireCap { std::vector<uint8_t> bytes; int32_t st = -999; uint64_t req_id = 0u; };
  WireCap wcap;
  auto wdone = [](void* ctx, uint64_t req_id, int32_t st, const uint8_t* p, size_t n) noexcept {
    auto* c = static_cast<WireCap*>(ctx);
    c->req_id = req_id;
    c->st = st;
    if (n > 0u && p != nullptr) c->bytes.assign(p, p + n);
  };
  const uint64_t kBatchWireReqId = 0xBADC0FFE12345678ULL;
  assert(NoteVaultHostRegistration::wire_to_direct_note_vault(
      vault_reg.ops(), surf, kBatchWireReqId, NV_DIRECT_METHOD_SUBMIT_BATCH,
      vb.batchBytes().data(), vb.batchBytes().size(), wdone, &wcap) == NV_MOD_OK);
  assert(wcap.st == NV_MOD_OK && wcap.req_id == kBatchWireReqId && !wcap.bytes.empty() && wcap.bytes[0] == 0u);

  // Hostile C host calling on_err while returning NV_MOD_OK must fail wire_to_direct with NV_MOD_CODEC
  {
    NvModNoteVaultHostOps hostile_ops = *vault_reg.ops();
    hostile_ops.submit_batch = +[](void*, NvSurfaceToken, const uint8_t*, size_t, uint32_t* fop,
                                   NvBytesSink on_ok, void* ok_ctx, NvBytesSink on_err, void* err_ctx) noexcept -> int32_t {
      if (fop) *fop = NV_DIRECT_BATCH_NO_OP_INDEX;
      nv::host::invoke_bytes_sink(on_ok, ok_ctx, {});
      nv::host::invoke_str_sink(on_err, err_ctx, "bogus-err-on-ok");
      return NV_MOD_OK;
    };
    WireCap hostile_cap;
    assert(NoteVaultHostRegistration::wire_to_direct_note_vault(
        &hostile_ops, surf, kBatchWireReqId, NV_DIRECT_METHOD_SUBMIT_BATCH,
        vb.batchBytes().data(), vb.batchBytes().size(), wdone, &hostile_cap) == NV_MOD_CODEC);
    assert(hostile_cap.st == -999);
  }

  return 0;
}
