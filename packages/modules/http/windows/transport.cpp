// C ABI of the transport.
#include <nv/http/windows/transport.h>

#include <new>

#include "exchange.hpp"

using nv::http::windows::Exchange;
using nv::http::windows::Session;

struct NvHttpWinSession {
  std::shared_ptr<Session> session;
};

struct NvHttpWinExchange {
  std::shared_ptr<Exchange> exchange;
};

namespace {

/// Exceptions, in practice `std::bad_alloc`, must not reach the caller.
template <typename Body>
int32_t guarded(Body body) noexcept {
  try {
    return body();
  } catch (...) {
    return NV_MOD_INTERNAL_ERROR;
  }
}

}  // namespace

extern "C" {

int32_t nv_http_win_session_open(const NvHttpTransportConfig* config, NvHttpWinSession** out) {
  return guarded([&]() -> int32_t {
    std::shared_ptr<Session> session;
    const int32_t status = Session::open(*config, session);
    if (status == NV_MOD_OK) *out = new NvHttpWinSession{std::move(session)};
    return status;
  });
}

void nv_http_win_session_close(NvHttpWinSession* session) { delete session; }

int32_t nv_http_win_exchange_open(NvHttpWinSession* session, const NvHttpHop* hop, NvHttpWinExchange** out) {
  return guarded([&]() -> int32_t {
    auto handle = std::make_unique<NvHttpWinExchange>();
    handle->exchange = std::make_shared<Exchange>(session->session);
    const int32_t status = handle->exchange->open(*hop);
    if (status == NV_MOD_OK) *out = handle.release();
    return status;
  });
}

void nv_http_win_exchange_close(NvHttpWinExchange* exchange) {
  exchange->exchange->abort();
  delete exchange;
}

void nv_http_win_exchange_abort(NvHttpWinExchange* exchange) { exchange->exchange->abort(); }

void nv_http_win_exchange_send(NvHttpWinExchange* exchange) { exchange->exchange->send(); }

void nv_http_win_exchange_write(NvHttpWinExchange* exchange, const uint8_t* data, uint32_t len) {
  exchange->exchange->write(data, len);
}

void nv_http_win_exchange_receive(NvHttpWinExchange* exchange) { exchange->exchange->receive(); }

void nv_http_win_exchange_query(NvHttpWinExchange* exchange) { exchange->exchange->query(); }

void nv_http_win_exchange_read(NvHttpWinExchange* exchange, uint8_t* buffer, uint32_t len) {
  exchange->exchange->read(buffer, len);
}

uint8_t nv_http_win_exchange_wait(NvHttpWinExchange* exchange, uint32_t timeout_ms, uint32_t* count) {
  return static_cast<uint8_t>(exchange->exchange->wait(timeout_ms, *count));
}

NvStrSlice nv_http_win_exchange_head(NvHttpWinExchange* exchange) {
  NvStrSlice head{};
  guarded([&]() -> int32_t {
    head = exchange->exchange->head();
    return NV_MOD_OK;
  });
  return head;
}

NvStrSlice nv_http_win_exchange_resolved(NvHttpWinExchange* exchange) {
  return exchange->exchange->resolved();
}

void nv_http_win_exchange_connection(NvHttpWinExchange* exchange, NvHttpConnection* out) {
  *out = exchange->exchange->connection();
}

int32_t nv_http_win_exchange_authenticate(NvHttpWinExchange* exchange, bool proxy, uint8_t scheme,
                                          NvStrSlice username, NvStrSlice password) {
  return guarded([&] { return exchange->exchange->authenticate(proxy, scheme, username, password); });
}

int32_t nv_http_win_exchange_identify(NvHttpWinExchange* exchange, const NvHttpIdentity* identity) {
  return guarded([&] { return exchange->exchange->identify(*identity); });
}

}  // extern "C"
