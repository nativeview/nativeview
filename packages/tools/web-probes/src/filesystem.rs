//! Dev/E2E-only probe driving the active host's `FilesystemService` (the generated web host
//! binding over `nativeview-filesystem-web`) from page JS.

use std::cell::RefCell;
use std::collections::HashMap;

use js_sys::{Array, Function, Promise, Uint8Array};
use nativeview_abi::{NvModStatus, SurfaceId};
use nativeview_filesystem::{
    AccessMode, FileFilter, FilePickerOptions, FilesystemService, SaveFileOptions,
    StandardPathKind,
};
use wasm_bindgen::prelude::*;

/// Promise `(resolve, reject)` callbacks by call id: host completions must be `Send`, JS functions
/// are not.
#[derive(Default)]
struct Calls {
    last_id: u32,
    pending: HashMap<u32, (Function, Function)>,
}

thread_local! {
    static CALLS: RefCell<Calls> = RefCell::default();
}

/// Settles call `id`: resolves with the value, or rejects with the negative `NvModStatus` code.
fn settle(id: u32, res: Result<JsValue, NvModStatus>) {
    let Some((resolve, reject)) = CALLS.with(|c| c.borrow_mut().pending.remove(&id)) else {
        return;
    };
    let _ = match res {
        Ok(value) => resolve.call1(&JsValue::NULL, &value),
        Err(status) => reject.call1(&JsValue::NULL, &JsValue::from(status.as_i32())),
    };
}

fn strings(items: Vec<String>) -> JsValue {
    items.into_iter().map(JsValue::from).collect::<Array>().into()
}

/// Calls one filesystem method on `surface_id`'s host and returns a promise for its result.
///
/// `op` is `capabilities` (array of booleans in declaration order), `path` (`flag` is the
/// `StandardPathKind`), `pick` (`arg` holds comma-separated extensions; `flag` bit 0 allows several
/// items, bit 1 picks directories), `save` (`arg` is the default name), `read`, `write` (`data`),
/// `delete`, `persist`, `resolve`, `check`, `request` (`flag` is the `AccessMode`), or `release`.
#[wasm_bindgen]
pub fn host_services_filesystem(
    surface_id: u32,
    op: &str,
    arg: &str,
    flag: u8,
    data: &[u8],
) -> Promise {
    let id = CALLS.with(|c| {
        let mut calls = c.borrow_mut();
        calls.last_id = calls.last_id.wrapping_add(1);
        calls.last_id
    });
    let promise = Promise::new(&mut |resolve, reject| {
        CALLS.with(|c| c.borrow_mut().pending.insert(id, (resolve, reject)));
    });
    let mut service = None;
    if let (Some(surface), Some(hooks)) = (SurfaceId::from_raw(surface_id), super::services::hooks()) {
        (hooks.with_service_slots)(surface, &mut |slots| service = slots.get::<FilesystemService>().cloned());
    }
    match service {
        Some(fs) => call(id, &fs, op, arg, flag, data),
        None => settle(id, Err(NvModStatus::Unsupported)),
    }
    promise
}

fn call(id: u32, fs: &FilesystemService, op: &str, arg: &str, flag: u8, data: &[u8]) {
    let mode = if flag == AccessMode::ReadWrite as u8 { AccessMode::ReadWrite } else { AccessMode::Read };
    match op {
        "capabilities" => settle(id, fs.capabilities().map(|c| {
            [
                c.supports_app_storage,
                c.supports_user_dirs,
                c.supports_pick_files,
                c.supports_pick_directories,
                c.supports_save_in_place,
                c.supports_file_io,
                c.supports_persistable_grants,
                c.supports_raw_paths,
            ]
            .into_iter()
            .map(JsValue::from)
            .collect::<Array>()
            .into()
        })),
        "path" => {
            let kind = match flag {
                1 => StandardPathKind::Data,
                2 => StandardPathKind::Cache,
                3 => StandardPathKind::Config,
                4 => StandardPathKind::Temp,
                5 => StandardPathKind::Documents,
                _ => StandardPathKind::Downloads,
            };
            settle(id, fs.standard_path(kind).map(JsValue::from));
        }
        "pick" => {
            let extensions: Vec<&str> = arg.split(',').filter(|e| !e.is_empty()).collect();
            let opts = FilePickerOptions {
                title: None,
                initial_dir: None,
                filters: if extensions.is_empty() { Vec::new() } else { vec![FileFilter::new("Files", extensions)] },
                allow_multiple: flag & 1 != 0,
                pick_directories: flag & 2 != 0,
            };
            fs.pick_files(opts, Box::new(move |r| settle(id, r.map(strings))));
        }
        "save" => {
            let opts = SaveFileOptions {
                title: None,
                default_name: Some(arg.to_owned()),
                initial_dir: None,
                filters: Vec::new(),
            };
            fs.save_file(opts, Box::new(move |r| {
                settle(id, r.map(|uri| uri.map_or(JsValue::NULL, JsValue::from)));
            }));
        }
        "read" => {
            fs.read_file(arg, Box::new(move |r| {
                settle(id, r.map(|bytes| Uint8Array::from(bytes.as_slice()).into()));
            }));
        }
        "write" => {
            fs.write_file(arg, data, Box::new(move |r| settle(id, r.map(|()| JsValue::TRUE))));
        }
        "delete" => {
            fs.delete_file(arg, Box::new(move |r| settle(id, r.map(|()| JsValue::TRUE))));
        }
        "persist" => {
            fs.persist_grant(arg, mode, Box::new(move |r| settle(id, r.map(JsValue::from))));
        }
        "resolve" => {
            fs.resolve_grant(arg, Box::new(move |r| settle(id, r.map(JsValue::from))));
        }
        "check" => {
            fs.check_grant(arg, mode, Box::new(move |r| settle(id, r.map(|s| JsValue::from(s as u8)))));
        }
        "request" => {
            fs.request_grant(arg, mode, Box::new(move |r| settle(id, r.map(|s| JsValue::from(s as u8)))));
        }
        "release" => {
            fs.release_grant(arg, Box::new(move |r| settle(id, r.map(|()| JsValue::TRUE))));
        }
        _ => settle(id, Err(NvModStatus::InvalidArg)),
    }
}
