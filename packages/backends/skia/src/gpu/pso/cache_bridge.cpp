#include <cstddef>
#include <cstdint>

struct SkData;
struct SkString;

extern "C" {
void C_SkData_unref(const SkData* data);

typedef SkData* (*NvPersistentCacheLoadFn)(void* ctx, const SkData* key);
typedef void (*NvPersistentCacheStoreFn)(void* ctx, const SkData* key, const SkData* data);
}

// Matches `sk_sp<SkData>` single-pointer layout and non-trivial destructor C++ ABI so
// `PersistentCache::load` returns via the exact indirect return register (`x8` on arm64,
// `rdi` on x86_64) expected by `GrMtlPipelineStateBuilder::finalize`.
struct NvSkDataSp {
    SkData* fPtr;
    explicit NvSkDataSp(SkData* ptr) noexcept : fPtr(ptr) {}
    NvSkDataSp(const NvSkDataSp&) = delete;
    NvSkDataSp& operator=(const NvSkDataSp&) = delete;
    NvSkDataSp(NvSkDataSp&& other) noexcept : fPtr(other.fPtr) { other.fPtr = nullptr; }
    ~NvSkDataSp() noexcept {
        if (fPtr) {
            C_SkData_unref(fPtr);
        }
    }
};

// Matches `GrContextOptions::PersistentCache` Itanium C++ ABI vtable layout:
//   vtable[0..1]: complete / deleting destructors
//   vtable[2]:    sk_sp<SkData> load(const SkData& key)
//   vtable[3]:    void store(const SkData& key, const SkData& data)
//   vtable[4]:    void store(const SkData& key, const SkData& data, const SkString& description)
class NvGrPersistentCacheBase {
public:
    virtual ~NvGrPersistentCacheBase() = default;
    virtual NvSkDataSp load(const SkData& key) = 0;
    virtual void store(const SkData& key, const SkData& data) = 0;
    virtual void store(const SkData& key, const SkData& data, const SkString& /*description*/) {
        this->store(key, data);
    }
};

class NvGrPersistentCache final : public NvGrPersistentCacheBase {
public:
    NvGrPersistentCache(
        void* ctx,
        NvPersistentCacheLoadFn load_fn,
        NvPersistentCacheStoreFn store_fn
    ) noexcept
        : ctx_(ctx), load_fn_(load_fn), store_fn_(store_fn) {}

    NvSkDataSp load(const SkData& key) override {
        return NvSkDataSp(load_fn_ ? load_fn_(ctx_, &key) : nullptr);
    }

    using NvGrPersistentCacheBase::store;

    void store(const SkData& key, const SkData& data) override {
        if (store_fn_) {
            store_fn_(ctx_, &key, &data);
        }
    }

private:
    void* ctx_;
    NvPersistentCacheLoadFn load_fn_;
    NvPersistentCacheStoreFn store_fn_;
};

extern "C" void* nv_skia_persistent_cache_create(
    void* ctx,
    NvPersistentCacheLoadFn load_fn,
    NvPersistentCacheStoreFn store_fn
) {
    return static_cast<NvGrPersistentCacheBase*>(
        new NvGrPersistentCache(ctx, load_fn, store_fn)
    );
}
