/* Strict ISO C11 header-cleanliness check for `nve/image/image_cache_abi.h` and
 * `nve/image/nve_image_cache_policy.generated.h` (zero C++ extensions, zero warnings). */
#include <stddef.h>
#include <stdint.h>

#include <nve/image/image_cache_abi.h>
#include <nve/image/nve_image_cache_policy.generated.h>

_Static_assert(NVE_IMAGE_LOOKUP_MISS == 0, "MISS discriminant");
_Static_assert(NVE_IMAGE_LOOKUP_HIT == 1, "HIT discriminant");
_Static_assert(NVE_IMAGE_LOOKUP_IN_FLIGHT == 2, "IN_FLIGHT discriminant");
_Static_assert(NVE_IMAGE_LOOKUP_FAILED_BACKOFF == 3, "FAILED_BACKOFF discriminant");
_Static_assert(NVE_IMAGE_LOOKUP_INVALID == 4, "INVALID discriminant");

_Static_assert(NVE_IMAGE_DECODE_BUCKETS_COUNT == 13u, "13 decode buckets");
_Static_assert(NVE_SMALL_ICON_NATURAL_THRESHOLD_PX == 256u, "small icon threshold");
_Static_assert(NVE_SYNC_INLINE_DECODE_MAX_BYTES == 4096u, "sync inline decode cap");
_Static_assert(NVE_MAX_PENDING_DECODE_JOBS == 64u, "pending decode job cap");
_Static_assert(NVE_FAILED_DECODE_RETRY_MS == 2000u, "failed decode retry backoff");
_Static_assert(NVE_MAX_IMAGE_URL_BYTES == 262144u, "max image URL bytes");

int main(void) {
  NveImageLookupResult res;
  res.status = NVE_IMAGE_LOOKUP_MISS;
  res.bucket = NVE_IMAGE_DECODE_BUCKETS[0];
  res.generation = 1u;
  res.width = 0u;
  res.height = 0u;
  res.user_handle = 0u;
  return (res.status == NVE_IMAGE_LOOKUP_MISS && res.bucket == 32u) ? 0 : 1;
}
