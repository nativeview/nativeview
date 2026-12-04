// Negative compile test: each `NV_EXPECT_*` define must make this file fail to compile, and the
// plain file must compile (so the failure is the guarded misuse, not a broken include).
#include "nv/host/table_reader.hpp"
#include "nv/host/xxh64.hpp"

constexpr auto kValid = nv::host::field(3, 8, 8, NV_FIELD_U32);
constexpr auto kValidKey = nv::host::Key64::of("nv.visual");

#if defined(NV_EXPECT_BAD_FIELD_BITS)
constexpr auto kBad = nv::host::field(0, 24, 16, NV_FIELD_U32);  // shift + bits > 32
#elif defined(NV_EXPECT_BAD_FIELD_ZERO)
constexpr auto kBad = nv::host::field(0, 0, 0, NV_FIELD_U32);  // zero width
#elif defined(NV_EXPECT_BAD_FIELD_WORD)
constexpr auto kBad = nv::host::field(31, 0, 32, NV_FIELD_STR);  // second string word past 32
#elif defined(NV_EXPECT_BAD_KEY)
constexpr auto kBad = nv::host::Key64::of("\xED\xA0\x80");  // lone surrogate is not a Rust &str
#endif

int main() { return kValid.bits == 8 && kValidKey.value != 0 ? 0 : 1; }
