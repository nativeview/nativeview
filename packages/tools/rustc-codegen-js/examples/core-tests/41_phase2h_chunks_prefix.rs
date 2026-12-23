//! End-to-end regression test for Phase 2H `ByteSet` seed eliminations (0 ByteSeeds):
//! 1. `slice::as_chunks`, `as_chunks_mut`, `as_rchunks`, `as_flattened`, `as_flattened_mut` on
//!    `[u8]`, `[u32]`, and struct slices stay 100% in the Object model (0 ByteSet types).
//! 2. `#[repr(C)]` flattened prefix-header casts (`*const SubOps -> *const OpsHeader`), nested
//!    field-0 casts (`*mut Container<SubOps> -> *mut SubOps`), and `c_void` round-trips
//!    (`Box::from_raw(ops_ptr.cast::<Container<SubOps>>())`) stay 100% in the Object model.

#![no_main]

use core::ffi::c_void;

#[allow(improper_ctypes)]
unsafe extern "C" {
    fn js_log_i32(x: i32);
    fn js_log_str(s: &str);
}

fn log_i(x: i32) {
    unsafe { js_log_i32(x) }
}

fn log_s(s: &str) {
    unsafe { js_log_str(s) }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OpsHeader {
    abi_version: u32,
    struct_size: u32,
    interface_id: u32,
    reserved: u32,
    schema_hash: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SubOps {
    abi_version: u32,
    struct_size: u32,
    interface_id: u32,
    reserved: u32,
    schema_hash: u64,
    host_ctx: *mut c_void,
    extra: u32,
}

#[repr(C)]
struct ReprCContainer<T> {
    ops: T,
    drop_arg: *mut c_void,
    tag: u32,
}

#[inline(never)]
unsafe fn read_header_direct(ops: *const SubOps) -> (u32, u32) {
    let hdr = unsafe { *ops.cast::<OpsHeader>() };
    (hdr.abi_version, hdr.reserved)
}

#[inline(never)]
unsafe fn read_header_erased(ops: *const c_void) -> (u32, u64) {
    let hdr = unsafe { *ops.cast::<OpsHeader>() };
    (hdr.interface_id, hdr.schema_hash)
}

#[no_mangle]
pub extern "C" fn rust_entry() {
    // 1. as_chunks / as_chunks_mut / as_flattened / as_rchunks on u32 slice (Vec-backed)
    let mut words: Vec<u32> = vec![1, 2, 3, 4, 5, 6, 7];
    let (chunks, rem) = words[1..].as_chunks::<2>();
    assert_eq!(chunks.len(), 3);
    assert_eq!(rem.len(), 0);
    let sum: u32 = chunks.iter().map(|c| c[0] * 10 + c[1]).sum();
    log_i(sum as i32); // 23 + 45 + 67 = 135

    // Mutable chunks: element mutation + whole-chunk overwrite + value copy isolation
    {
        let (mchunks, mrem) = words.as_chunks_mut::<2>();
        assert_eq!(mchunks.len(), 3);
        assert_eq!(mrem, &[7]);
        let snapshot: [u32; 2] = mchunks[0];
        mchunks[0][1] = 20;
        *(&mut mchunks[1]) = [30, 40];
        assert_eq!(snapshot, [1, 2]);
        let flat = mchunks.as_flattened();
        assert_eq!(flat, &[1, 20, 30, 40, 5, 6]);
        mchunks.as_flattened_mut()[5] = 60;
    }
    assert_eq!(words, vec![1, 20, 30, 40, 5, 60, 7]);
    log_i(words[3] as i32); // 40
    log_i(words[5] as i32); // 60

    // as_chunks on u8 slice + u32::from_le_bytes
    let bytes: Vec<u8> = vec![0x01, 0x02, 0x03, 0x04, 0x10, 0x20, 0x30, 0x40, 0x99];
    let (bchunks, brem) = bytes.as_chunks::<4>();
    assert_eq!(bchunks.len(), 2);
    assert_eq!(brem, &[0x99]);
    let w0 = u32::from_le_bytes(bchunks[0]);
    let w1 = u32::from_le_bytes(bchunks[1]);
    log_i(w0 as i32); // 0x04030201 = 67305985
    log_i(w1 as i32); // 0x40302010 = 1076895760

    // as_rchunks on slice
    let (rrem, rchunks) = bytes.as_rchunks::<4>();
    assert_eq!(rrem, &[0x01]);
    assert_eq!(rchunks[0], [0x02, 0x03, 0x04, 0x10]);
    log_i(rchunks.len() as i32); // 2

    // Empty slice chunks
    let empty: &[u32] = &[];
    let (ec, er) = empty.as_chunks::<4>();
    assert_eq!(ec.len(), 0);
    assert_eq!(er.len(), 0);
    assert_eq!(ec.as_flattened().len(), 0);

    // 2. #[repr(C)] flattened prefix-header & field-0 container casts + c_void round-trip
    let sub = SubOps {
        abi_version: 3,
        struct_size: core::mem::size_of::<SubOps>() as u32,
        interface_id: 77,
        reserved: 5,
        schema_hash: 0x1234_5678_9abc_def0,
        host_ctx: core::ptr::null_mut(),
        extra: 99,
    };
    let raw_box = Box::into_raw(Box::new(ReprCContainer {
        ops: sub,
        drop_arg: core::ptr::null_mut(),
        tag: 4242,
    }));
    let ops_ptr: *const SubOps = raw_box.cast::<SubOps>();
    let (ver, res) = unsafe { read_header_direct(ops_ptr) };
    log_i(ver as i32); // 3
    log_i(res as i32); // 5

    let erased: *const c_void = ops_ptr.cast::<c_void>();
    let (iid, hash) = unsafe { read_header_erased(erased) };
    assert_eq!(hash, 0x1234_5678_9abc_def0);
    log_i(iid as i32); // 77

    // Round-trip back from erased field-0 pointer to Box<ReprCContainer<SubOps>>
    let recovered = unsafe { Box::from_raw(erased.cast_mut().cast::<ReprCContainer<SubOps>>()) };
    log_i(recovered.tag as i32); // 4242
    log_i(recovered.ops.extra as i32); // 99
    drop(recovered);

    // 3. Box<dyn FnOnce> (capturing closure) via VTableShim in Object model
    let captured_a = String::from("hello");
    let captured_b: i32 = 37;
    let once_fn: Box<dyn FnOnce(i32) -> i32> =
        Box::new(move |x: i32| x + captured_b + captured_a.len() as i32);
    log_i(once_fn(100)); // 100 + 37 + 5 = 142

    // 4. std::sync::LazyLock (tagged enum Data<T, F>, 0 ByteSeeds)
    static LAZY_VAL: std::sync::LazyLock<(i32, String)> =
        std::sync::LazyLock::new(|| (55, String::from("lazy")));
    log_i(LAZY_VAL.0 + LAZY_VAL.1.len() as i32); // 59
    let local_lazy = std::sync::LazyLock::new(|| 123i32);
    log_i(*local_lazy); // 123

    // 5. Weak::new() drop (raw-to-ZST cast on usize::MAX), null aggregate cast, and empty const slice
    let w: std::rc::Weak<SubOps> = std::rc::Weak::new();
    assert!(w.upgrade().is_none());
    drop(w);
    let null_sub: *const SubOps = core::ptr::null();
    assert!(null_sub.cast::<()>().is_null());
    assert!(null_sub.cast::<()>().cast::<SubOps>().is_null());
    const EMPTY_SLICE_PTR: *const [u8] =
        core::ptr::slice_from_raw_parts(core::ptr::NonNull::<u8>::dangling().as_ptr(), 0);
    assert_eq!(unsafe { (&*EMPTY_SLICE_PTR).len() }, 0);

    // 6. Arc<[T; N]> as Arc<[T]> coercion (empty + non-empty) + clone + deref + drop
    let empty_arc: std::sync::Arc<[i32]> = std::sync::Arc::new([]);
    let empty_arc_2 = empty_arc.clone();
    assert_eq!(empty_arc_2.len(), 0);
    let non_empty_arc: std::sync::Arc<[i32]> = std::sync::Arc::new([11, 22, 33]);
    let non_empty_arc_2 = non_empty_arc.clone();
    assert_eq!(&*non_empty_arc_2, &[11, 22, 33]);
    log_i(non_empty_arc_2[1]); // 22

    // 7. Rc<Box<dyn Fn() -> i32>> coerced to Rc<dyn Fn() -> i32> (direct fat-ptr dyn tail)
    let inner_box: Box<dyn Fn() -> i32> = Box::new(|| 777);
    let rc_dyn: std::rc::Rc<dyn Fn() -> i32> = std::rc::Rc::new(inner_box);
    log_i((*rc_dyn)()); // 777

    // 8. Arc::make_mut / Rc::make_mut (shared strong ref + live weak ref) + slice::from_ref on enum field
    let mut a1 = std::sync::Arc::new(SubOps {
        abi_version: 1,
        struct_size: 0,
        interface_id: 2,
        reserved: 3,
        schema_hash: 4,
        host_ctx: core::ptr::null_mut(),
        extra: 10,
    });
    let a2 = a1.clone();
    std::sync::Arc::make_mut(&mut a1).extra = 25;
    assert_eq!(a2.extra, 10);
    let _a1_weak = std::sync::Arc::downgrade(&a1);
    std::sync::Arc::make_mut(&mut a1).extra = 35;
    log_i(a1.extra as i32); // 35

    let opt_pair = Some((90i32, 9i32));
    if let Some(ref inner) = opt_pair {
        let s = core::slice::from_ref(inner);
        log_i(s[0].0 + s[0].1); // 99
    }

    // 9. Arc<ZST>::into_raw + increment_strong_count + from_raw (Waker::from(Arc<Zst>))
    struct ZstWake;
    let z_arc = std::sync::Arc::new(ZstWake);
    let z_raw = std::sync::Arc::into_raw(z_arc);
    unsafe {
        std::sync::Arc::increment_strong_count(z_raw);
        let z_a = std::sync::Arc::from_raw(z_raw);
        let z_b = std::sync::Arc::from_raw(z_raw);
        log_i(std::sync::Arc::strong_count(&z_a) as i32); // 2
        drop(z_a);
        drop(z_b);
    }

    log_s("phase2h ok");
}
