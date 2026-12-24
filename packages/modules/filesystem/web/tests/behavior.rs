//! Native target integration tests for `nativeview-filesystem-web`: verifies `WebFilesystem`,
//! `web_filesystem()`, `web_filesystem_service()`, and `web_filesystem_host_ops()` over the
//! Direct-FFI host ops boundary. Browser JS host tests live in `js/host.test.mjs`.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_filesystem::{
    AccessMode, DirectFilesystemClient, FilePickerOptions, FilesystemAsyncBackend,
    FilesystemBackend, GrantState, SaveFileOptions, StandardPathKind,
};
use nativeview_filesystem_web::{
    web_filesystem, web_filesystem_host_ops, web_filesystem_service,
};

fn await_async<T: Send + 'static>(
    start: impl FnOnce(Box<dyn FnOnce(Result<T, NvModStatus>) + Send>),
) -> Result<T, NvModStatus> {
    let slot = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    start(Box::new(move |res| {
        *out.lock().expect("slot lock") = Some(res);
    }));
    slot.lock().expect("slot lock").take().expect("async callback fired")
}

#[test]
fn web_filesystem_service_and_host_ops_round_trip() {
    let fs = web_filesystem();
    let caps = fs.capabilities().expect("capabilities");
    assert!(caps.supports_app_storage);
    assert!(caps.supports_file_io);

    let service = web_filesystem_service();
    assert_eq!(
        service.standard_path(StandardPathKind::Data).expect("data path"),
        "/mem/data"
    );

    let owned_ops = web_filesystem_host_ops(Arc::clone(&fs));
    let client = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    let uri = "/mem/data/note.bin";
    let bytes = vec![0x01, 0x02, 0xfe, 0xff];
    await_async(|cb| {
        client.write_file(uri, &bytes, cb);
    })
    .expect("write_file");

    let read = await_async(|cb| {
        client.read_file(uri, cb);
    })
    .expect("read_file");
    assert_eq!(read, bytes);

    let token = await_async(|cb| {
        client.persist_grant(uri, AccessMode::ReadWrite, cb);
    })
    .expect("persist_grant");
    assert_eq!(
        await_async(|cb| {
            client.resolve_grant(&token, cb);
        })
        .expect("resolve_grant"),
        uri
    );
    assert_eq!(
        await_async(|cb| {
            client.check_grant(uri, AccessMode::ReadWrite, cb);
        })
        .expect("check_grant"),
        GrantState::Granted
    );
    assert_eq!(
        await_async(|cb| {
            client.request_grant(uri, AccessMode::Read, cb);
        })
        .expect("request_grant"),
        GrantState::Granted
    );
    await_async(|cb| {
        client.release_grant(&token, cb);
    })
    .expect("release_grant");
    assert_eq!(
        await_async(|cb| {
            client.resolve_grant(&token, cb);
        }),
        Err(NvModStatus::NotFound)
    );
    await_async(|cb| {
        client.delete_file(uri, cb);
    })
    .expect("delete_file");
    assert_eq!(
        await_async(|cb| {
            client.read_file(uri, cb);
        }),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        await_async(|cb| {
            client.read_file("", cb);
        }),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        await_async(|cb| {
            client.read_file("bad\0uri", cb);
        }),
        Err(NvModStatus::InvalidArg)
    );

    let picked = await_async(|cb| {
        client.pick_files(
            FilePickerOptions {
                title: None,
                initial_dir: None,
                filters: Vec::new(),
                allow_multiple: false,
                pick_directories: false,
            },
            cb,
        );
    })
    .expect("pick_files");
    assert!(!picked.is_empty());

    let saved = await_async(|cb| {
        client.save_file(
            SaveFileOptions {
                title: None,
                default_name: Some("out.bin".into()),
                initial_dir: None,
                filters: Vec::new(),
            },
            cb,
        );
    })
    .expect("save_file");
    assert!(saved.is_some());
}
