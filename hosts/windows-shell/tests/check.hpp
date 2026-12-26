#pragma once

#include <cstdlib>
#include <iostream>

namespace nv::win::test {

inline void configure_test_process() {
#if defined(_WIN32)
  // A debug CRT abort dialog would keep the test executable locked after a failure.
  _set_abort_behavior(0u, _WRITE_ABORT_MSG | _CALL_REPORTFAULT);
#endif
}

}  // namespace nv::win::test

#define NV_CHECK(expr)                                                                         \
  do {                                                                                          \
    if (!(expr)) {                                                                              \
      std::cerr << "NV_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr << "\n"; \
      std::abort();                                                                             \
    }                                                                                           \
  } while (0)
