use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_filesystem::spec::wire::{
    dispatch_filesystem_wire, dispatch_filesystem_wire_async, WireFilesystemClient,
};
use nativeview_filesystem::spec::{
    FilesystemAsyncBackend, FilesystemBackend as GeneratedFilesystemBackend,
};
use nativeview_filesystem::{
    box_filesystem_backend_host_ops, DirectFilesystemClient, FileFilter, FilePickerOptions,
    FilesystemBackend, MemoryFilesystem, NativeFilesystem, SaveFileOptions, StandardPathKind,
    METHOD_PICK_FILES, METHOD_SAVE_FILE, METHOD_STANDARD_PATH, NV_MOD_FILESYSTEM_SERVICE_ID,
};
use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};

struct GenAdapter(Arc<MemoryFilesystem>);

impl GeneratedFilesystemBackend for GenAdapter {
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus> {
        self.0.standard_path(kind).map_err(NvModStatus::from)
    }
}

impl FilesystemAsyncBackend for GenAdapter {
    fn pick_files(
        &self,
        opts: FilePickerOptions,
        on_done: Box<dyn FnOnce(Result<Vec<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.0.pick_files(&opts).map_err(NvModStatus::from));
        None
    }

    fn save_file(
        &self,
        opts: SaveFileOptions,
        on_done: Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.0.save_file(&opts).map_err(NvModStatus::from));
        None
    }
}

struct DirectWireLoopback(GenAdapter);

impl ByteTransport for DirectWireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NV_MOD_FILESYSTEM_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_filesystem_wire(&self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_done: TransportDoneFn,
    ) {
        if service_id != NV_MOD_FILESYSTEM_SERVICE_ID.0 {
            on_done(Err(TransportError::Unsupported));
            return;
        }
        dispatch_filesystem_wire_async(&self.0, method_id, req, on_done);
    }
}

fn await_pick(
    backend: &impl FilesystemAsyncBackend,
    opts: FilePickerOptions,
) -> Result<Vec<String>, NvModStatus> {
    let slot = Arc::new(Mutex::new(None));
    let slot_c = Arc::clone(&slot);
    let _ = backend.pick_files(
        opts,
        Box::new(move |res| {
            *slot_c.lock().expect("pick_files slot lock") = Some(res);
        }),
    );
    slot.lock()
        .expect("pick_files slot lock")
        .take()
        .expect("pick_files must complete")
}

fn await_save(
    backend: &impl FilesystemAsyncBackend,
    opts: SaveFileOptions,
) -> Result<Option<String>, NvModStatus> {
    let slot = Arc::new(Mutex::new(None));
    let slot_c = Arc::clone(&slot);
    let _ = backend.save_file(
        opts,
        Box::new(move |res| {
            *slot_c.lock().expect("save_file slot lock") = Some(res);
        }),
    );
    slot.lock()
        .expect("save_file slot lock")
        .take()
        .expect("save_file must complete")
}

#[test]
fn filesystem_memory_native_direct_c_abi_async_and_truncation_fuzz() {
    let fs_mem = Arc::new(MemoryFilesystem::new());

    // ServiceSlots single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn FilesystemBackend>(fs_mem.clone())
        .build();
    let handle = slots.get::<dyn FilesystemBackend>().expect("fs slot");
    for (kind, expected) in [
        (StandardPathKind::Data, "/mem/data"),
        (StandardPathKind::Cache, "/mem/cache"),
        (StandardPathKind::Config, "/mem/config"),
        (StandardPathKind::Temp, "/mem/tmp"),
        (StandardPathKind::Documents, "/mem/documents"),
        (StandardPathKind::Downloads, "/mem/downloads"),
    ] {
        assert_eq!(handle.standard_path(kind).unwrap(), expected);
    }

    let pick_opts = FilePickerOptions {
        title: Some("Select Assets".into()),
        initial_dir: Some("/mem/documents".into()),
        filters: vec![FileFilter::new("Images", ["png", "webp"])],
        allow_multiple: true,
        pick_directories: false,
    };
    let save_opts = SaveFileOptions {
        title: Some("Export Scene".into()),
        default_name: Some("scene.nv".into()),
        initial_dir: None,
        filters: vec![FileFilter::new("NV Binary", ["nv"])],
    };

    assert_eq!(
        handle.pick_files(&pick_opts).unwrap(),
        vec!["/mem/documents/sample.txt".to_string()]
    );
    assert_eq!(
        handle.save_file(&save_opts).unwrap().as_deref(),
        Some("/mem/documents/output.bin")
    );

    // Direct C-ABI host ops (sync standard_path + async pick_files / save_file).
    let owned_ops = box_filesystem_backend_host_ops(fs_mem.clone());
    let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert_eq!(
        direct.standard_path(StandardPathKind::Config).unwrap(),
        "/mem/config"
    );
    assert_eq!(
        await_pick(&direct, pick_opts.clone()).unwrap(),
        vec!["/mem/documents/sample.txt".to_string()]
    );
    fs_mem.set_pick_files_result(Err(ServiceError::Cancelled));
    assert_eq!(
        await_pick(&direct, pick_opts.clone()),
        Err(NvModStatus::Cancelled)
    );
    fs_mem.set_pick_files_result(Ok(vec!["/mem/documents/sample.txt".into()]));
    assert_eq!(
        await_save(&direct, save_opts.clone()).unwrap().as_deref(),
        Some("/mem/documents/output.bin")
    );

    // Wire remote ByteTransport roundtrip (sync + async).
    let wire = WireFilesystemClient::new(DirectWireLoopback(GenAdapter(fs_mem.clone())));
    assert_eq!(
        wire.standard_path(StandardPathKind::Cache).unwrap(),
        "/mem/cache"
    );
    assert_eq!(
        await_pick(&wire, pick_opts.clone()).unwrap(),
        vec!["/mem/documents/sample.txt".to_string()]
    );
    assert_eq!(
        await_save(&wire, save_opts).unwrap().as_deref(),
        Some("/mem/documents/output.bin")
    );

    // Safe non-modal native standard paths.
    let native = NativeFilesystem::new();
    for kind in [
        StandardPathKind::Data,
        StandardPathKind::Cache,
        StandardPathKind::Config,
        StandardPathKind::Temp,
        StandardPathKind::Documents,
        StandardPathKind::Downloads,
    ] {
        assert!(!native.standard_path(kind).unwrap().is_empty());
    }

    // Prefix truncation + PRNG fuzz on generated wire codecs and dispatchers.
    let valid_picker = nativeview_abi::codec::with_stack_writer::<512, _>(
        |w| nativeview_abi::codec::NvEncode::encode(&pick_opts, w),
        |b| b.to_vec(),
    )
    .unwrap();
    for len in 0..valid_picker.len() {
        let mut r = nativeview_abi::codec::ByteReader::new(&valid_picker[..len]);
        assert!(<FilePickerOptions as nativeview_abi::codec::NvDecode>::decode(&mut r).is_err());
    }
    let adapter = GenAdapter(fs_mem);
    let mut seed: u64 = 0xF11E_5757_5EED_0002;
    let mut next_u8 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFF) as u8
    };
    for i in 0..512 {
        let len = i % 64;
        let buf: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        let _ = dispatch_filesystem_wire(&adapter, METHOD_STANDARD_PATH, &buf, |_| {});
        let _ = dispatch_filesystem_wire(&adapter, 99, &buf, |_| {});
        for method in [METHOD_PICK_FILES, METHOD_SAVE_FILE, 99] {
            dispatch_filesystem_wire_async(&adapter, method, &buf, Box::new(|_| {}));
        }
    }
}
