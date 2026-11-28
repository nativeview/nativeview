//! Criterion benchmark comparing all 4 hybrid capability dispatch tiers across 5 realistic
//! operations (`clear`, `set_preferred_scheme(Dark)`, `write_text("hello")`, `current()` 12-byte
//! POD struct, and `read_text()`):
//! 1. **Direct Rust (`ServiceHandle<dyn Backend>`)** — single-binary lock-free `ServiceSlots`
//! 2. **Direct C-ABI (`NveMod*HostOps`)** — cross-language/hot-reload flat C fn pointers + `NveBytesSink`
//! 3. **Zero-Waste `wire` (`ByteTransport`)** — positional `nve-codec` (`&[]`, `[u8; 1]`, raw `&[u8]`, `[u8; 12]`)
//! 4. **Legacy `NveBinValue` / `NveHostCallbacks`** — framed `BinWriter` + `BinValueView` + `NveHostCallbacks::invoke`

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use core::ffi::c_void;
    use core::mem::size_of;
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{Criterion, criterion_group};
    use nve_abi::codec::{
        ByteReader, ByteSink, ByteTransport, CodecError, SliceWriter, TransportDoneFn,
        TransportError, call_sync_decode, with_stack_writer,
    };
    use nve_abi::{
        BinValueView, BinWriter, DirectOpsHeader, InterfaceId, NveBufferSlice, NveBytesSink,
        NveHostCallbacks, NveHostStatus, NveModStatus, SurfaceId, SurfaceToken,
        direct_call_opt_bytes_sink, direct_check_status, invoke_bytes_sink,
        NVE_DIRECT_ABI_VERSION,
    };
    use nve_host_services::{
        SLOT_CLIPBOARD, ServiceHandle, ServiceSlot, ServiceSlotId, ServiceSlots,
    };

    const SVC_ID: u32 = 0x10BB_0001;
    const SCHEMA_HASH: u64 = 0x1234_5678_9ABC_DEF0;
    const METHOD_CLEAR: u32 = 1;
    const METHOD_SET_SCHEME: u32 = 2;
    const METHOD_WRITE_TEXT: u32 = 3;
    const METHOD_CURRENT: u32 = 4;
    const METHOD_READ_TEXT: u32 = 5;

    #[repr(u8)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ColorScheme {
        Light = 1,
        Dark = 2,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct ThemeSnapshot {
        scheme: u8,
        high_contrast: u8,
        motion: u8,
        pad: u8,
        accent_rgba: u32,
        font_scale: f32,
    }

    trait BenchBackend: Send + Sync {
        fn clear(&self) -> Result<(), NveModStatus>;
        fn set_preferred_scheme(&self, scheme: ColorScheme) -> Result<(), NveModStatus>;
        fn write_text(&self, text: &str) -> Result<(), NveModStatus>;
        fn current(&self) -> Result<ThemeSnapshot, NveModStatus>;
        fn read_text(&self) -> Result<Option<&str>, NveModStatus>;
    }

    impl ServiceSlot for dyn BenchBackend {
        const SLOT: ServiceSlotId = SLOT_CLIPBOARD;
    }

    struct MemBackend {
        snap: ThemeSnapshot,
        text: &'static str,
    }

    impl BenchBackend for MemBackend {
        #[inline(never)]
        fn clear(&self) -> Result<(), NveModStatus> {
            black_box(self.snap.pad);
            Ok(())
        }
        #[inline(never)]
        fn set_preferred_scheme(&self, scheme: ColorScheme) -> Result<(), NveModStatus> {
            black_box(scheme as u8);
            Ok(())
        }
        #[inline(never)]
        fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
            black_box(text.len());
            Ok(())
        }
        #[inline(never)]
        fn current(&self) -> Result<ThemeSnapshot, NveModStatus> {
            Ok(black_box(self.snap))
        }
        #[inline(never)]
        fn read_text(&self) -> Result<Option<&str>, NveModStatus> {
            Ok(Some(black_box(self.text)))
        }
    }

    // ---- Tier 1b: Direct C-ABI `NveMod*HostOps` ----
    #[repr(C)]
    struct DirectHostOps {
        header: DirectOpsHeader,
        host_ctx: *mut c_void,
        clear: unsafe extern "C" fn(*mut c_void, SurfaceToken) -> i32,
        set_scheme: unsafe extern "C" fn(*mut c_void, SurfaceToken, u8) -> i32,
        write_text: unsafe extern "C" fn(*mut c_void, SurfaceToken, *const u8, usize) -> i32,
        current: unsafe extern "C" fn(*mut c_void, SurfaceToken, *mut ThemeSnapshot) -> i32,
        read_text: unsafe extern "C" fn(*mut c_void, SurfaceToken, NveBytesSink, *mut c_void) -> i32,
    }

    unsafe extern "C" fn ops_clear(ctx: *mut c_void, _: SurfaceToken) -> i32 {
        // SAFETY: `ctx` points to the live `MemBackend` owned by `bench_direct_ffi`.
        let b = unsafe { &*ctx.cast::<MemBackend>() };
        match b.clear() {
            Ok(()) => 0,
            Err(e) => e.as_i32(),
        }
    }

    unsafe extern "C" fn ops_set_scheme(ctx: *mut c_void, _: SurfaceToken, scheme: u8) -> i32 {
        // SAFETY: `ctx` points to the live `MemBackend` owned by `bench_direct_ffi`.
        let b = unsafe { &*ctx.cast::<MemBackend>() };
        let s = match scheme {
            1 => ColorScheme::Light,
            2 => ColorScheme::Dark,
            _ => return NveModStatus::InvalidArg.as_i32(),
        };
        match b.set_preferred_scheme(s) {
            Ok(()) => 0,
            Err(e) => e.as_i32(),
        }
    }

    unsafe extern "C" fn ops_write_text(
        ctx: *mut c_void,
        _: SurfaceToken,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` points to the live `MemBackend` owned by `bench_direct_ffi`.
        let b = unsafe { &*ctx.cast::<MemBackend>() };
        let bytes = if len == 0 {
            &[][..]
        } else {
            // SAFETY: caller guarantees `(ptr, len)` is valid for the duration of the call.
            unsafe { core::slice::from_raw_parts(ptr, len) }
        };
        let Ok(s) = core::str::from_utf8(bytes) else {
            return NveModStatus::InvalidArg.as_i32();
        };
        match b.write_text(s) {
            Ok(()) => 0,
            Err(e) => e.as_i32(),
        }
    }

    unsafe extern "C" fn ops_current(
        ctx: *mut c_void,
        _: SurfaceToken,
        out: *mut ThemeSnapshot,
    ) -> i32 {
        // SAFETY: `ctx` points to the live `MemBackend` owned by `bench_direct_ffi`.
        let b = unsafe { &*ctx.cast::<MemBackend>() };
        match b.current() {
            Ok(snap) => {
                // SAFETY: caller provides a valid, aligned writable `ThemeSnapshot` out-pointer.
                unsafe { out.write(snap) };
                0
            }
            Err(e) => e.as_i32(),
        }
    }

    unsafe extern "C" fn ops_read_text(
        ctx: *mut c_void,
        _: SurfaceToken,
        on_ok: NveBytesSink,
        ok_ctx: *mut c_void,
    ) -> i32 {
        // SAFETY: `ctx` points to the live `MemBackend` owned by `bench_direct_ffi`.
        let b = unsafe { &*ctx.cast::<MemBackend>() };
        match b.read_text() {
            Ok(None) => NveModStatus::OkNone.as_i32(),
            Ok(Some(s)) => {
                // SAFETY: `on_ok` and `ok_ctx` come from `direct_call_opt_bytes_sink`.
                unsafe { invoke_bytes_sink(Some(on_ok), ok_ctx, s.as_bytes()) };
                0
            }
            Err(e) => e.as_i32(),
        }
    }

    // ---- Tier 2a: Zero-Waste `ByteTransport` ----
    struct ZeroWasteTransport<'a>(&'a MemBackend);

    impl ByteTransport for ZeroWasteTransport<'_> {
        #[inline(never)]
        fn call_sync(
            &self,
            _service_id: u32,
            method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            match method_id {
                METHOD_CLEAR => {
                    if !req.is_empty() {
                        return Err(TransportError::Codec(CodecError::TrailingBytes(req.len())));
                    }
                    self.0.clear().map_err(TransportError::from)?;
                    on_reply(&[]);
                    Ok(())
                }
                METHOD_SET_SCHEME => {
                    let mut r = ByteReader::new(req);
                    let raw = r.read_u8()?;
                    r.finish()?;
                    let s = if raw == 1 { ColorScheme::Light } else { ColorScheme::Dark };
                    self.0.set_preferred_scheme(s).map_err(TransportError::from)?;
                    on_reply(&[]);
                    Ok(())
                }
                METHOD_WRITE_TEXT => {
                    let s = core::str::from_utf8(req)
                        .map_err(|_| TransportError::Codec(CodecError::InvalidUtf8))?;
                    self.0.write_text(s).map_err(TransportError::from)?;
                    on_reply(&[]);
                    Ok(())
                }
                METHOD_CURRENT => {
                    if !req.is_empty() {
                        return Err(TransportError::Codec(CodecError::TrailingBytes(req.len())));
                    }
                    let snap = self.0.current().map_err(TransportError::from)?;
                    let mut buf = [0u8; 12];
                    let mut w = SliceWriter::new(&mut buf);
                    w.put_u8(snap.scheme)?;
                    w.put_u8(snap.high_contrast)?;
                    w.put_u8(snap.motion)?;
                    w.put_u8(snap.pad)?;
                    w.put_u32(snap.accent_rgba)?;
                    w.put_f32(snap.font_scale)?;
                    on_reply(w.written());
                    Ok(())
                }
                METHOD_READ_TEXT => {
                    if !req.is_empty() {
                        return Err(TransportError::Codec(CodecError::TrailingBytes(req.len())));
                    }
                    match self.0.read_text().map_err(TransportError::from)? {
                        None => on_reply(&[0u8]),
                        Some(s) => with_stack_writer::<512, _>(
                            |w| {
                                w.put_u8(1)?;
                                w.put_raw(s.as_bytes())
                            },
                            |buf| on_reply(buf),
                        )?,
                    }
                    Ok(())
                }
                _ => Err(TransportError::Unsupported),
            }
        }

        fn call_async(&self, _: u32, _: u32, _: &[u8], done: TransportDoneFn) {
            done(Err(TransportError::Unsupported));
        }
    }

    // ---- Tier 2b: Legacy `NveBinValue` / `NveHostCallbacks` ----
    unsafe extern "C" fn legacy_invoke(
        ctx: *mut c_void,
        _service_id: u32,
        method_id: u32,
        _request_id: u64,
        request: NveBufferSlice,
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        // SAFETY: `ctx` points to the live `MemBackend` owned by `bench_direct_ffi`.
        let b = unsafe { &*ctx.cast::<MemBackend>() };
        let req = if request.len == 0 {
            &[][..]
        } else {
            // SAFETY: caller provides a valid `NveBufferSlice` for the duration of `legacy_invoke`.
            unsafe { core::slice::from_raw_parts(request.ptr, request.len) }
        };
        let mut writer = BinWriter::with_capacity(64);
        match method_id {
            METHOD_CLEAR => {
                let _ = b.clear();
                writer.null();
            }
            METHOD_SET_SCHEME => {
                if let Ok(v) = BinValueView::parse(req)
                    && let Some(code) = v.as_i64()
                {
                    let s = if code == 1 { ColorScheme::Light } else { ColorScheme::Dark };
                    let _ = b.set_preferred_scheme(s);
                }
                writer.null();
            }
            METHOD_WRITE_TEXT => {
                if let Ok(v) = BinValueView::parse(req)
                    && let Some(s) = v.as_str()
                {
                    let _ = b.write_text(s);
                }
                writer.null();
            }
            METHOD_CURRENT => {
                let snap = b.current().expect("current");
                writer.map(|m| {
                    m.key("scheme").i64(i64::from(snap.scheme));
                    m.key("high_contrast").bool(snap.high_contrast != 0);
                    m.key("motion").i64(i64::from(snap.motion));
                    m.key("pad").i64(i64::from(snap.pad));
                    m.key("accent_rgba").i64(i64::from(snap.accent_rgba));
                    m.key("font_scale").f64(f64::from(snap.font_scale));
                });
            }
            METHOD_READ_TEXT => {
                if let Ok(Some(s)) = b.read_text() {
                    writer.str(s);
                } else {
                    writer.null();
                }
            }
            _ => return NveHostStatus::Unsupported as i32,
        }
        let resp = writer.finish().expect("bin writer");
        if resp.len() > out_cap {
            return NveHostStatus::BufferTooSmall as i32;
        }
        // SAFETY: `resp.len() <= out_cap` and `out_buf`/`out_len` are valid non-overlapping outputs.
        unsafe {
            core::ptr::copy_nonoverlapping(resp.as_ptr(), out_buf, resp.len());
            *out_len = resp.len();
        }
        NveHostStatus::Ok as i32
    }

    #[inline]
    fn invoke_legacy(cb: &NveHostCallbacks, method_id: u32, req: &[u8], out: &mut [u8]) -> usize {
        let mut out_len = 0usize;
        let invoke = cb.invoke.expect("legacy invoke fn");
        // SAFETY: `cb` points to the live `MemBackend` and `out` has capacity `out.len()`.
        let st = unsafe {
            invoke(
                cb.host_ctx,
                SVC_ID,
                method_id,
                0,
                NveBufferSlice::from_slice(req),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len,
            )
        };
        debug_assert_eq!(st, 0);
        out_len
    }

    #[inline]
    fn check_empty(reply: &[u8]) -> Result<(), TransportError> {
        if reply.is_empty() {
            Ok(())
        } else {
            Err(TransportError::Codec(CodecError::TrailingBytes(reply.len())))
        }
    }

    fn bench_direct_ffi(c: &mut Criterion) {
        let backend = Arc::new(MemBackend {
            snap: ThemeSnapshot {
                scheme: ColorScheme::Dark as u8,
                high_contrast: 1,
                motion: 1,
                pad: 0,
                accent_rgba: 0x1122_3344,
                font_scale: 1.5,
            },
            text: "hello",
        });

        let trait_arc: Arc<dyn BenchBackend> = Arc::clone(&backend) as Arc<dyn BenchBackend>;
        let slots = ServiceSlots::builder().set(trait_arc).build();
        let handle: ServiceHandle<dyn BenchBackend> = slots.handle().expect("slot handle");

        let ops = DirectHostOps {
            header: DirectOpsHeader {
                abi_version: NVE_DIRECT_ABI_VERSION,
                struct_size: size_of::<DirectHostOps>() as u32,
                interface_id: InterfaceId(SVC_ID),
                reserved: 0,
                schema_hash: SCHEMA_HASH,
            },
            host_ctx: Arc::as_ptr(&backend).cast_mut().cast(),
            clear: ops_clear,
            set_scheme: ops_set_scheme,
            write_text: ops_write_text,
            current: ops_current,
            read_text: ops_read_text,
        };
        let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
        let wire = ZeroWasteTransport(&backend);
        let legacy_cb = NveHostCallbacks {
            host_ctx: Arc::as_ptr(&backend).cast_mut().cast(),
            invoke: Some(legacy_invoke),
            channel_publish: None,
        };

        // 1. clear()
        let mut g = c.benchmark_group("direct_ffi/clear");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.clear().is_ok()));
        });
        g.bench_function("2_direct_c_abi", |b| {
            b.iter(|| {
                // SAFETY: `ops.host_ctx` points to live `backend`.
                let st = unsafe { (ops.clear)(ops.host_ctx, surface) };
                black_box(
                    direct_check_status(st, NveModStatus::from_i32, || NveModStatus::Codec).is_ok(),
                )
            });
        });
        g.bench_function("3_zero_waste_wire", |b| {
            b.iter(|| black_box(call_sync_decode(&wire, SVC_ID, METHOD_CLEAR, &[], check_empty).is_ok()));
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut w = BinWriter::with_capacity(16);
                w.null();
                let req = w.finish().expect("req");
                let mut out = [0u8; 256];
                black_box(invoke_legacy(&legacy_cb, METHOD_CLEAR, &req, &mut out))
            });
        });
        g.finish();

        // 2. set_preferred_scheme(Dark)
        let mut g = c.benchmark_group("direct_ffi/set_preferred_scheme");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.set_preferred_scheme(black_box(ColorScheme::Dark)).is_ok()));
        });
        g.bench_function("2_direct_c_abi", |b| {
            b.iter(|| {
                // SAFETY: `ops.host_ctx` points to live `backend`.
                let st = unsafe { (ops.set_scheme)(ops.host_ctx, surface, black_box(ColorScheme::Dark as u8)) };
                black_box(
                    direct_check_status(st, NveModStatus::from_i32, || NveModStatus::Codec).is_ok(),
                )
            });
        });
        g.bench_function("3_zero_waste_wire", |b| {
            b.iter(|| {
                let req = [black_box(ColorScheme::Dark as u8)];
                black_box(call_sync_decode(&wire, SVC_ID, METHOD_SET_SCHEME, &req, check_empty).is_ok())
            });
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut w = BinWriter::with_capacity(16);
                w.i64(i64::from(black_box(ColorScheme::Dark as u8)));
                let req = w.finish().expect("req");
                let mut out = [0u8; 256];
                black_box(invoke_legacy(&legacy_cb, METHOD_SET_SCHEME, &req, &mut out))
            });
        });
        g.finish();

        // 3. write_text("hello")
        let mut g = c.benchmark_group("direct_ffi/write_text");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.write_text(black_box("hello")).is_ok()));
        });
        g.bench_function("2_direct_c_abi", |b| {
            b.iter(|| {
                let s = black_box("hello");
                // SAFETY: `ops.host_ctx` is live and `(s.as_ptr(), s.len())` is valid UTF-8.
                let st = unsafe { (ops.write_text)(ops.host_ctx, surface, s.as_ptr(), s.len()) };
                black_box(
                    direct_check_status(st, NveModStatus::from_i32, || NveModStatus::Codec).is_ok(),
                )
            });
        });
        g.bench_function("3_zero_waste_wire", |b| {
            b.iter(|| {
                let s = black_box("hello");
                black_box(call_sync_decode(&wire, SVC_ID, METHOD_WRITE_TEXT, s.as_bytes(), check_empty).is_ok())
            });
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut w = BinWriter::with_capacity(32);
                w.str(black_box("hello"));
                let req = w.finish().expect("req");
                let mut out = [0u8; 256];
                black_box(invoke_legacy(&legacy_cb, METHOD_WRITE_TEXT, &req, &mut out))
            });
        });
        g.finish();

        // 4. current() -> 12-byte POD ThemeSnapshot
        let mut g = c.benchmark_group("direct_ffi/current_pod_12b");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.current().expect("current")));
        });
        g.bench_function("2_direct_c_abi", |b| {
            b.iter(|| {
                let mut out = ThemeSnapshot {
                    scheme: 0, high_contrast: 0, motion: 0, pad: 0, accent_rgba: 0, font_scale: 0.0,
                };
                // SAFETY: `ops.host_ctx` is live and `&mut out` is valid writable storage.
                let st = unsafe { (ops.current)(ops.host_ctx, surface, &mut out) };
                direct_check_status(st, NveModStatus::from_i32, || NveModStatus::Codec)
                    .expect("current status");
                black_box(out)
            });
        });
        g.bench_function("3_zero_waste_wire", |b| {
            b.iter(|| {
                black_box(
                    call_sync_decode(&wire, SVC_ID, METHOD_CURRENT, &[], |reply| {
                        let mut r = ByteReader::new(reply);
                        let snap = ThemeSnapshot {
                            scheme: r.read_u8()?,
                            high_contrast: r.read_u8()?,
                            motion: r.read_u8()?,
                            pad: r.read_u8()?,
                            accent_rgba: r.read_u32()?,
                            font_scale: r.read_f32()?,
                        };
                        r.finish()?;
                        Ok(snap)
                    })
                    .expect("wire current"),
                )
            });
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut out = [0u8; 256];
                let out_len = invoke_legacy(&legacy_cb, METHOD_CURRENT, &[], &mut out);
                let v = BinValueView::parse(&out[..out_len]).expect("parse bin");
                let mut snap = ThemeSnapshot {
                    scheme: 0, high_contrast: 0, motion: 0, pad: 0, accent_rgba: 0, font_scale: 0.0,
                };
                for (k, val) in v.as_map().expect("map") {
                    match k {
                        "scheme" => snap.scheme = val.as_i64().expect("scheme") as u8,
                        "high_contrast" => {
                            snap.high_contrast = u8::from(val.as_bool().expect("high_contrast"));
                        }
                        "motion" => snap.motion = val.as_i64().expect("motion") as u8,
                        "pad" => snap.pad = val.as_i64().expect("pad") as u8,
                        "accent_rgba" => snap.accent_rgba = val.as_i64().expect("accent") as u32,
                        "font_scale" => snap.font_scale = val.as_f64().expect("scale") as f32,
                        _ => {}
                    }
                }
                black_box(snap)
            });
        });
        g.finish();

        // 5. read_text() -> Option<String>
        let mut g = c.benchmark_group("direct_ffi/read_text");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.read_text().expect("read_text").map(str::len)));
        });
        g.bench_function("2_direct_c_abi_borrowed_sink", |b| {
            b.iter(|| {
                let len = direct_call_opt_bytes_sink(
                    |sink, ctx| {
                        // SAFETY: `ops.host_ctx` is live and `sink`/`ctx` come from `direct_call_opt_bytes_sink`.
                        unsafe { (ops.read_text)(ops.host_ctx, surface, sink, ctx) }
                    },
                    |bytes| core::str::from_utf8(bytes).map(str::len).map_err(|_| NveModStatus::Codec),
                    NveModStatus::from_i32,
                    || NveModStatus::Codec,
                )
                .expect("read_text sink");
                black_box(len)
            });
        });
        g.bench_function("3_zero_waste_wire", |b| {
            b.iter(|| {
                let len = call_sync_decode(&wire, SVC_ID, METHOD_READ_TEXT, &[], |reply| {
                    match reply.split_first() {
                        Some((&0, &[])) => Ok(None),
                        Some((&1, rest)) => Ok(Some(
                            core::str::from_utf8(rest)
                                .map_err(|_| TransportError::Codec(CodecError::InvalidUtf8))?
                                .len(),
                        )),
                        _ => Err(TransportError::Codec(CodecError::BadBool(
                            reply.first().copied().unwrap_or(2),
                        ))),
                    }
                })
                .expect("wire read_text");
                black_box(len)
            });
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut out = [0u8; 256];
                let out_len = invoke_legacy(&legacy_cb, METHOD_READ_TEXT, &[], &mut out);
                let v = BinValueView::parse(&out[..out_len]).expect("parse bin");
                black_box(v.as_str().expect("str").len())
            });
        });
        g.finish();
    }

    criterion_group!(benches, bench_direct_ffi);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
