//! Real C++20 (`-std=c++20 -Wall -Wextra -Werror -fsanitize=address,undefined`) runtime test
//! exercising EXT-2, EXT-3, EXT-4, EXT-5 against the live Rust `phase5_ext` staticlib.

use std::path::Path;
use std::process::Command;

use crate::common;
use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

use super::{NATIVE_RUST_PROVIDER_SRC, PHASE5_EXT_SPEC, temp_test_dir};

const CPP_DRIVER_SRC: &str = r#"
#include "Phase5ExtHybridSpec.generated.hpp"

#include <atomic>
#include <cassert>
#include <chrono>
#include <cstdio>
#include <future>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

extern "C" {
using NvDoneFn = void (*)(void*, uint64_t, int32_t, const uint8_t*, size_t);
using NvEventSinkFn = int32_t (*)(void*, NvSurfaceToken, uint32_t, uint32_t, uint32_t, const uint8_t*, size_t);
uint64_t nv_test_phase5_last_cancelled();
void nv_test_phase5_set_event_sink(NvEventSinkFn sink, void* ctx);
int32_t nv_test_phase5_wire_sync(uint32_t method_id, const uint8_t* req_ptr, size_t req_len, NvDoneFn on_done, void* ctx);
int32_t nv_test_phase5_wire_async(uint64_t request_id, uint32_t method_id, const uint8_t* req_ptr, size_t req_len, NvDoneFn on_done, void* ctx);
}

static void require(bool cond, const char* msg) {
  if (!cond) {
    std::fprintf(stderr, "FAIL: %s\n", msg);
    std::fflush(stderr);
    std::abort();
  }
}

/// Real wire transport backed directly by the live Rust `dispatch_phase5_ext_wire` /
/// `dispatch_phase5_ext_wire_async` + `set_rust_module_event_sink`.
class LiveRustWireTransport final : public nv::host::ServiceTransport {
 public:
  LiveRustWireTransport() {
    nv_test_phase5_set_event_sink(&LiveRustWireTransport::on_rust_event, this);
  }
  ~LiveRustWireTransport() override { nv_test_phase5_set_event_sink(nullptr, nullptr); }

  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_PHASE5_EXT_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    struct SyncCtx {
      int32_t status = NV_MOD_OK;
      std::vector<uint8_t> reply;
    } ctx;
    nv_test_phase5_wire_sync(
        method_id, request.data(), request.size(),
        [](void* raw, uint64_t, int32_t st, const uint8_t* p, size_t n) {
          auto* c = static_cast<SyncCtx*>(raw);
          c->status = st;
          if (p && n > 0) c->reply.assign(p, p + n);
        },
        &ctx);
    if (ctx.status != NV_MOD_OK) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(ctx.status, "rust wire error"));
    }
    return ctx.reply;
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)> on_done) override {
    if (service_id != NV_MOD_PHASE5_EXT_SERVICE_ID) {
      if (on_done) {
        on_done(nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service")));
      }
      return {};
    }
    const uint64_t req_id = next_req_.fetch_add(1u, std::memory_order_relaxed);
    auto* cb_ptr = new std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)>(
        std::move(on_done));
    nv_test_phase5_wire_async(
        req_id, method_id, request.data(), request.size(),
        [](void* raw, uint64_t, int32_t st, const uint8_t* p, size_t n) {
          auto* cb = static_cast<std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)>*>(raw);
          if (*cb) {
            if (st != NV_MOD_OK) {
              (*cb)(nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(st, "rust async err")));
            } else {
              std::vector<uint8_t> out;
              if (p && n > 0) out.assign(p, p + n);
              (*cb)(std::move(out));
            }
          }
          delete cb;
        },
        cb_ptr);
    return nv::host::AsyncCallHandle([req_id]() {
      uint8_t payload[8];
      for (int i = 0; i < 8; ++i) payload[i] = static_cast<uint8_t>((req_id >> (i * 8)) & 0xFFu);
      nv_test_phase5_wire_async(0u, 0u, payload, 8u,
                                [](void*, uint64_t, int32_t, const uint8_t*, size_t) {}, nullptr);
    });
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> listener) override {
    if (service_id != NV_MOD_PHASE5_EXT_SERVICE_ID) return {};
    std::lock_guard<std::mutex> lk(mu_);
    const uint64_t id = ++next_sub_;
    subs_.push_back({id, std::move(listener)});
    return nv::host::EventSubscription([this, id]() {
      std::lock_guard<std::mutex> g(mu_);
      std::erase_if(subs_, [id](const auto& s) { return s.id == id; });
    });
  }

 private:
  struct Sub {
    uint64_t id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };
  static int32_t on_rust_event(void* ctx, NvSurfaceToken, uint32_t, uint32_t event_id,
                               uint32_t flags, const uint8_t* p, size_t n) {
    auto* self = static_cast<LiveRustWireTransport*>(ctx);
    std::vector<std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>> copy;
    {
      std::lock_guard<std::mutex> lk(self->mu_);
      for (const auto& s : self->subs_) copy.push_back(s.fn);
    }
    std::span<const uint8_t> sp(p, n);
    for (const auto& fn : copy) fn(event_id, flags, sp);
    return 0;
  }

  std::atomic<uint64_t> next_req_{1u};
  std::mutex mu_;
  uint64_t next_sub_ = 0u;
  std::vector<Sub> subs_;
};

int main() {
  using namespace nv::hybrid;
  auto tx = std::make_shared<LiveRustWireTransport>();
  Phase5ExtClient client(tx);

  // 1. EXT-5: Nested + recursive tagged union (all 5 variants including Box<AstNode> and Vec<AstNode>).
  std::vector<AstNode> children;
  children.push_back(AstNode{AstNode::Empty{}});
  children.push_back(AstNode{AstNode::Text{"cpp-hello"}});
  children.push_back(AstNode{AstNode::Span{10u, 20u}});
  children.push_back(AstNode{AstNode::Link{
      "https://nativeview.org",
      nv::host::Box<AstNode>::make(AstNode::Link{
          "nested",
          nv::host::Box<AstNode>::make(AstNode::Text{"leaf"}),
      }),
  }});
  AstNode root{AstNode::Paragraph{7u, std::move(children)}};

  // 2. EXT-3: Subscribe to push events BEFORE mutating.
  int updated_count = 0;
  uint32_t last_rev = 0;
  AstNode last_ev_node{};
  auto sub_upd = client.on_doc_updated([&](const Phase5ExtOnDocUpdatedEvent& ev) {
    ++updated_count;
    last_rev = ev.revision;
    last_ev_node = ev.node;
  });
  std::string last_status;
  auto sub_status = client.on_last_status([&](const Phase5ExtOnLastStatusEvent& ev) {
    last_status = ev.status;
  });

  // 3. EXT-4: Open handle, round-trip AST, update (pushes events), async summarize (EXT-2), close.
  {
    auto open_res = client.open_doc("cpp-doc", root);
    require(open_res.has_value(), "open_doc succeeded");
    DocHandle doc = std::move(open_res.value());
    require(!doc.is_closed(), "handle open");
    require(client.live_handle_count().value() == 1u, "1 live handle");

    auto read_res = client.read_doc(doc);
    require(read_res.has_value(), "read_doc succeeded");
    require(read_res.value() == root, "recursive AstNode round-trip exact match");

    AstNode updated{AstNode::Span{3u, 9u}};
    auto upd_res = client.update_doc(doc, updated);
    require(upd_res.has_value() && upd_res.value() == 2u, "update_doc rev 2");
    require(updated_count == 1 && last_rev == 2u && last_ev_node == updated, "EXT-3 on_doc_updated received");
    require(last_status == "doc:1:rev:2", "EXT-3 retained on_last_status received");

    // EXT-2: live async summarize_async via generated dispatch_phase5_ext_wire_async.
    std::promise<nv::host::Expected<std::string, DirectError>> prom;
    auto fut = prom.get_future();
    auto call_h = client.summarize_async(doc, 5u, [&](auto res) { prom.set_value(std::move(res)); });
    auto sum = fut.get();
    require(sum.has_value() && sum.value() == "cpp-doc:r2:span(3,9)", "EXT-2 async summarize matched");

    // EXT-2: cancellation.
    auto cancel_h = client.summarize_async(doc, 9999u, [](auto) {});
    cancel_h.cancel();
    require(nv_test_phase5_last_cancelled() != 0u, "EXT-2 async cancel reached Rust");

    // EXT-4: explicit close() -> use-after-close + double-close both fail with NV_MOD_NULL_HANDLE.
    require(doc.close().has_value(), "first close() succeeded");
    require(doc.is_closed(), "handle closed after close()");
    require(client.live_handle_count().value() == 0u, "0 live handles after close()");

    auto double_close = doc.close();
    require(!double_close.has_value() && double_close.error().code() == NV_MOD_NULL_HANDLE,
            "double close returns NV_MOD_NULL_HANDLE");

    auto after_close = client.read_doc(doc);
    require(!after_close.has_value() && after_close.error().code() == NV_MOD_NULL_HANDLE,
            "use-after-close returns NV_MOD_NULL_HANDLE");
  }

  // EXT-4: RAII scope-exit auto-close (no explicit close() call).
  {
    auto open2 = client.open_doc("raii-doc", AstNode{AstNode::Empty{}});
    require(open2.has_value(), "open2 ok");
    DocHandle scoped = std::move(open2.value());
    require(client.live_handle_count().value() == 1u, "1 live handle before scope exit");
  }
  require(client.live_handle_count().value() == 0u, "RAII ~Handle auto-closed handle in Rust");

  // EXT-4: explicit client.close_doc(h) consumes handle; second close fails.
  {
    auto open3 = client.open_doc("explicit-close", AstNode{AstNode::Empty{}});
    DocHandle h3 = std::move(open3.value());
    auto c1 = client.close_doc(h3);
    require(c1.has_value() && h3.is_closed(), "client.close_doc closed handle");
    auto c2 = client.close_doc(h3);
    require(!c2.has_value() && c2.error().code() == NV_MOD_NULL_HANDLE, "double client.close_doc rejected");
  }

  // 4. Malformed-wire rejection (unknown tag, truncated, trailing bytes, depth > 64, zero handle).
  {
    const uint8_t bad_tag[] = {0xFFu};
    WireReader r1(bad_tag);
    (void)AstNode::decode_wire(r1);
    require(!r1.ok(), "unknown tag 0xFF rejected");

    const uint8_t trunc[] = {1u};
    WireReader r2(trunc);
    (void)AstNode::decode_wire(r2);
    require(!r2.ok(), "truncated Text variant rejected");

    const uint8_t trailing[] = {0u, 0xAAu};
    WireReader r3(trailing);
    (void)AstNode::decode_wire(r3);
    require(r3.ok() && !r3.require_end(), "trailing bytes rejected");

    std::vector<uint8_t> deep;
    for (int i = 0; i < 80; ++i) {
      deep.push_back(4u);  // Link
      deep.push_back(1u); deep.push_back(0u); deep.push_back(0u); deep.push_back(0u);
      deep.push_back('x');
    }
    deep.push_back(0u);
    WireReader r4(deep);
    (void)AstNode::decode_wire(r4);
    require(!r4.ok(), "recursion depth > 64 rejected");
  }

  std::printf("PHASE5_EXT_CPP_OK\n");
  return 0;
}
"#;

#[test]
fn cpp20_ext2_ext3_ext4_ext5_real_runtime() {
    if !common::require_tool("c++") {
        return;
    }
    let dir = temp_test_dir("cpp");
    let spec = parse_hybrid_rust_spec(PHASE5_EXT_SPEC).expect("parse phase5_ext");
    generate_hybrid_target(&spec, HybridTarget::Cpp)
        .expect("generate C++")
        .write_to_dir(&dir)
        .expect("write C++");

    let rustc = Rustc::locate();
    let rlib = rustc.build_hybrid_spec_lib(&dir, "phase5_ext", PHASE5_EXT_SPEC);
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, NATIVE_RUST_PROVIDER_SRC).expect("write provider");
    let staticlib = dir.join("libphase5_ext_provider.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib"],
        &[("phase5_ext", rlib.as_path())],
        &provider_rs,
        &staticlib,
    );

    let driver_cpp = dir.join("driver.cpp");
    std::fs::write(&driver_cpp, CPP_DRIVER_SRC).expect("write driver.cpp");
    let exe = dir.join("phase5_ext_cpp");
    let host_cxx_inc = Path::new(env!("CARGO_MANIFEST_DIR")).join("../host-cxx/include");
    let mut cmd = Command::new("c++");
    cmd.args([
        "-std=c++20",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-fsanitize=address,undefined",
        "-fno-sanitize-recover=all",
    ])
    .arg(format!("-I{}", dir.display()))
    .arg(format!("-I{}", host_cxx_inc.display()))
    .arg(&driver_cpp)
    .arg(&staticlib)
    .arg("-o")
    .arg(&exe);
    if cfg!(target_os = "linux") {
        cmd.args(["-lpthread", "-ldl", "-lm"]);
    }
    let build = cmd.output().expect("compile C++20 phase5_ext driver");
    assert!(
        build.status.success(),
        "C++20 phase5_ext compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe).output().expect("run C++20 phase5_ext driver");
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && stdout.contains("PHASE5_EXT_CPP_OK"),
        "C++20 phase5_ext run failed:\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
