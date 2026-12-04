//! Command handlers for [`DirectOsProbeApp`] invoking all 6 `Direct*Client` OS module ops
//! (`clipboard`, `filesystem`, `haptics`, `linking`, `secure-store`, `system-env`).

use std::sync::Arc;

use nativeview_abi::{BinWriter, NvModStatus, NvPropsRef};
use nativeview_clipboard::spec::ClipboardBackend as _;
use nativeview_clipboard::{ClipboardAsyncBackend as _, DirectClipboardClient};
use nativeview_filesystem::spec::FilesystemBackend as _;
use nativeview_filesystem::{
    DirectFilesystemClient, FileFilter, FilePickerOptions, FilesystemAsyncBackend as _,
    SaveFileOptions, StandardPathKind,
};
use nativeview_haptics::spec::HapticsBackend as _;
use nativeview_haptics::{DirectHapticsClient, ImpactStyle, NotificationHaptic};
use nativeview_linking::spec::LinkingBackend as _;
use nativeview_linking::DirectLinkingClient;
use nativeview_secure_store::spec::SecureStoreBackend as _;
use nativeview_secure_store::DirectSecureStoreClient;
use nativeview_system_env::spec::SystemEnvBackend as _;
use nativeview_system_env::DirectSystemEnvClient;

use super::{status_code, status_code_val, text_direction_u8, AsyncModuleKind, DirectOsProbeApp};

impl DirectOsProbeApp {
    pub(super) fn cmd_ops_presence(&mut self) {
        let (clip, fs, hap, lnk, sec, env_ok) = match self.direct_env {
            Some(env) => {
                // SAFETY: `env` was bound by `libnv_runtime` and remains valid for this call.
                unsafe {
                    (
                        DirectClipboardClient::from_env(env, Arc::clone(&self.local_async))
                            .is_some(),
                        DirectFilesystemClient::from_env(env, Arc::clone(&self.local_async))
                            .is_some(),
                        DirectHapticsClient::from_env(env, Arc::clone(&self.local_async)).is_some(),
                        DirectLinkingClient::from_env(env, Arc::clone(&self.local_async)).is_some(),
                        DirectSecureStoreClient::from_env(env, Arc::clone(&self.local_async))
                            .is_some(),
                        DirectSystemEnvClient::from_env(env, Arc::clone(&self.local_async))
                            .is_some(),
                    )
                }
            }
            None => (false, false, false, false, false, false),
        };
        let mut w = BinWriter::with_capacity(96);
        w.map(|m| {
            m.key("bound").bool(self.direct_env.is_some());
            m.key("clipboard").bool(clip);
            m.key("filesystem").bool(fs);
            m.key("haptics").bool(hap);
            m.key("linking").bool(lnk);
            m.key("secure_store").bool(sec);
            m.key("system_env").bool(env_ok);
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("ops_presence", &payload);
    }

    pub(super) fn cmd_clipboard_sync(&mut self, props: NvPropsRef<'_>) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectClipboardClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("clipboard_sync", NvModStatus::Unsupported);
            return;
        };
        let text = props.get("text").and_then(|v| v.as_str()).unwrap_or("");
        let do_write = props.get("write").and_then(|v| v.as_bool()).unwrap_or(true);
        let do_clear = props.get("clear").and_then(|v| v.as_bool()).unwrap_or(false);
        let write_status = if do_write {
            status_code(client.write_text(text))
        } else {
            NvModStatus::Ok.as_i32()
        };
        let has_res = client.has_text();
        let read_res = client.read_text();
        let clear_status = if do_clear {
            status_code(client.clear())
        } else {
            NvModStatus::Ok.as_i32()
        };
        let after_clear = if do_clear {
            client.has_text().unwrap_or(false)
        } else {
            false
        };
        let mut w = BinWriter::with_capacity(text.len().saturating_add(128));
        w.map(|m| {
            m.key("write_status").i64(i64::from(write_status));
            m.key("has_status").i64(i64::from(status_code_val(&has_res)));
            m.key("has_text").bool(*has_res.as_ref().unwrap_or(&false));
            m.key("read_status").i64(i64::from(status_code_val(&read_res)));
            match &read_res {
                Ok(Some(s)) => {
                    m.key("has_value").bool(true);
                    m.key("text").str(s);
                }
                _ => {
                    m.key("has_value").bool(false);
                    m.key("text").str("");
                }
            }
            m.key("clear_status").i64(i64::from(clear_status));
            m.key("after_clear_has_text").bool(after_clear);
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("clipboard_sync", &payload);
    }

    pub(super) fn cmd_clipboard_read_async(&mut self) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectClipboardClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("clipboard_async_done", NvModStatus::Unsupported);
            return;
        };
        let queue = Arc::clone(&self.async_events);
        let req_id = client.read_text_async(Box::new(move |res| {
            let mut w = BinWriter::with_capacity(128);
            w.map(|m| match res {
                Ok(Some(s)) => {
                    m.key("status").i64(0);
                    m.key("has_value").bool(true);
                    m.key("text").str(&s);
                }
                Ok(None) => {
                    m.key("status").i64(0);
                    m.key("has_value").bool(false);
                    m.key("text").str("");
                }
                Err(st) => {
                    m.key("status").i64(i64::from(st.as_i32()));
                    m.key("has_value").bool(false);
                    m.key("text").str("");
                }
            });
            queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(("clipboard_async_done".to_owned(), w.finish().unwrap_or_default()));
        }));
        self.last_async = req_id.map(|id| (AsyncModuleKind::Clipboard, id));
        self.push_async_started("clipboard", req_id.unwrap_or(0));
        self.flush_async_events();
    }

    pub(super) fn cmd_filesystem_std_path(&mut self, props: NvPropsRef<'_>) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectFilesystemClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("filesystem_std_path", NvModStatus::Unsupported);
            return;
        };
        let raw_kind = props.get("kind").and_then(|v| v.as_i64()).unwrap_or(3) as u8;
        let kind = StandardPathKind::try_from_u8(raw_kind).unwrap_or(StandardPathKind::Temp);
        let res = client.standard_path(kind);
        let mut w = BinWriter::with_capacity(128);
        w.map(|m| match &res {
            Ok(p) => {
                m.key("status").i64(0);
                m.key("path").str(p);
            }
            Err(st) => {
                m.key("status").i64(i64::from(st.as_i32()));
                m.key("path").str("");
            }
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("filesystem_std_path", &payload);
    }

    pub(super) fn cmd_filesystem_pick_files(&mut self, props: NvPropsRef<'_>) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectFilesystemClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("filesystem_pick_done", NvModStatus::Unsupported);
            return;
        };
        let opts = FilePickerOptions {
            title: Some(
                props.get("title").and_then(|v| v.as_str()).unwrap_or("Open").to_owned(),
            ),
            initial_dir: props.get("initial_dir").and_then(|v| v.as_str()).map(str::to_owned),
            filters: vec![FileFilter::new("Text", ["txt", "md"])],
            allow_multiple: props.get("allow_multiple").and_then(|v| v.as_bool()).unwrap_or(true),
            pick_directories: props
                .get("pick_directories")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        };
        let queue = Arc::clone(&self.async_events);
        let req_id = client.pick_files(
            opts,
            Box::new(move |res| {
                let mut w = BinWriter::with_capacity(128);
                w.map(|m| match res {
                    Ok(paths) => {
                        m.key("status").i64(0);
                        m.key("paths").array(|a| {
                            for p in &paths {
                                a.item().str(p);
                            }
                        });
                    }
                    Err(st) => {
                        m.key("status").i64(i64::from(st.as_i32()));
                        m.key("paths").array(|_| {});
                    }
                });
                queue
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(("filesystem_pick_done".to_owned(), w.finish().unwrap_or_default()));
            }),
        );
        self.last_async = req_id.map(|id| (AsyncModuleKind::Filesystem, id));
        self.push_async_started("filesystem_pick", req_id.unwrap_or(0));
        self.flush_async_events();
    }

    pub(super) fn cmd_filesystem_save_file(&mut self, props: NvPropsRef<'_>) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectFilesystemClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("filesystem_save_done", NvModStatus::Unsupported);
            return;
        };
        let opts = SaveFileOptions {
            title: Some(
                props.get("title").and_then(|v| v.as_str()).unwrap_or("Save").to_owned(),
            ),
            default_name: Some(
                props
                    .get("default_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("out.txt")
                    .to_owned(),
            ),
            initial_dir: None,
            filters: vec![FileFilter::new("Text", ["txt"])],
        };
        let queue = Arc::clone(&self.async_events);
        let req_id = client.save_file(
            opts,
            Box::new(move |res| {
                let mut w = BinWriter::with_capacity(128);
                w.map(|m| match res {
                    Ok(Some(path)) => {
                        m.key("status").i64(0);
                        m.key("has_path").bool(true);
                        m.key("path").str(&path);
                    }
                    Ok(None) => {
                        m.key("status").i64(0);
                        m.key("has_path").bool(false);
                        m.key("path").str("");
                    }
                    Err(st) => {
                        m.key("status").i64(i64::from(st.as_i32()));
                        m.key("has_path").bool(false);
                        m.key("path").str("");
                    }
                });
                queue
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(("filesystem_save_done".to_owned(), w.finish().unwrap_or_default()));
            }),
        );
        self.last_async = req_id.map(|id| (AsyncModuleKind::Filesystem, id));
        self.push_async_started("filesystem_save", req_id.unwrap_or(0));
        self.flush_async_events();
    }

    pub(super) fn cmd_cancel_last_async(&mut self) {
        let Some(env) = self.direct_env else { return };
        let cancelled = match self.last_async.take() {
            Some((AsyncModuleKind::Clipboard, req_id)) => {
                // SAFETY: `env` is live for this synchronous owner-thread call.
                let client =
                    unsafe { DirectClipboardClient::from_env(env, Arc::clone(&self.local_async)) };
                if let Some(c) = client {
                    c.cancel(req_id);
                    req_id
                } else {
                    0
                }
            }
            Some((AsyncModuleKind::Filesystem, req_id)) => {
                // SAFETY: `env` is live for this synchronous owner-thread call.
                let client =
                    unsafe { DirectFilesystemClient::from_env(env, Arc::clone(&self.local_async)) };
                if let Some(c) = client {
                    c.cancel(req_id);
                    req_id
                } else {
                    0
                }
            }
            None => 0,
        };
        let mut w = BinWriter::with_capacity(48);
        w.map(|m| {
            m.key("req_id").i64(cancelled as i64);
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("cancel_result", &payload);
    }

    pub(super) fn cmd_haptics_all(&mut self) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectHapticsClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("haptics_all", NvModStatus::Unsupported);
            return;
        };
        let statuses = [
            status_code(client.impact(ImpactStyle::Light)),
            status_code(client.impact(ImpactStyle::Medium)),
            status_code(client.impact(ImpactStyle::Heavy)),
            status_code(client.impact(ImpactStyle::Soft)),
            status_code(client.impact(ImpactStyle::Rigid)),
            status_code(client.notification(NotificationHaptic::Success)),
            status_code(client.notification(NotificationHaptic::Warning)),
            status_code(client.notification(NotificationHaptic::Error)),
            status_code(client.selection()),
        ];
        let first_err = statuses.iter().copied().find(|&s| s != 0).unwrap_or(0);
        let mut w = BinWriter::with_capacity(64);
        w.map(|m| {
            m.key("status").i64(i64::from(first_err));
            m.key("count").i64(statuses.len() as i64);
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("haptics_all", &payload);
    }

    pub(super) fn cmd_linking_probe(&mut self, props: NvPropsRef<'_>) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectLinkingClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("linking_probe", NvModStatus::Unsupported);
            return;
        };
        let url = props.get("url").and_then(|v| v.as_str()).unwrap_or("https://nv.dev");
        let do_open = props.get("open").and_then(|v| v.as_bool()).unwrap_or(false);
        let pending_res = client.take_pending_url();
        let can_res = client.can_open_url(url);
        let open_st = if do_open {
            status_code(client.open_url(url))
        } else {
            0
        };
        let mut w = BinWriter::with_capacity(192);
        w.map(|m| {
            m.key("pending_status")
                .i64(i64::from(status_code_val(&pending_res)));
            match &pending_res {
                Ok(Some(s)) => {
                    m.key("has_pending").bool(true);
                    m.key("pending_url").str(s);
                }
                _ => {
                    m.key("has_pending").bool(false);
                    m.key("pending_url").str("");
                }
            }
            m.key("can_open_status")
                .i64(i64::from(status_code_val(&can_res)));
            m.key("can_open").bool(*can_res.as_ref().unwrap_or(&false));
            m.key("open_status").i64(i64::from(open_st));
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("linking_probe", &payload);
    }

    pub(super) fn cmd_secure_store_probe(&mut self, props: NvPropsRef<'_>) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectSecureStoreClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("secure_store_probe", NvModStatus::Unsupported);
            return;
        };
        let service = props.get("service").and_then(|v| v.as_str()).unwrap_or("io.github.nativeview.probe");
        let account = props.get("account").and_then(|v| v.as_str()).unwrap_or("token");
        let repeat = props.get("repeat").and_then(|v| v.as_i64()).unwrap_or(1).max(0) as usize;
        let base = props.get("secret").and_then(|v| v.as_str()).unwrap_or("s3cr3t");
        let mut expected = Vec::with_capacity(base.len().saturating_mul(repeat));
        for i in 0..repeat {
            expected.extend_from_slice(base.as_bytes());
            if repeat > 1 {
                expected.push((i & 0xFF) as u8);
            }
        }
        let do_delete = props.get("delete").and_then(|v| v.as_bool()).unwrap_or(true);
        let set_st = status_code(client.set(service, account, &expected));
        let get_res = client.get(service, account);
        let (get_st, got_len, matches) = match &get_res {
            Ok(Some(bytes)) => (0, bytes.len() as i64, bytes.as_slice() == expected.as_slice()),
            Ok(None) => (0, -1, false),
            Err(st) => (st.as_i32(), -1, false),
        };
        let del_res = if do_delete {
            client.delete(service, account)
        } else {
            Ok(false)
        };
        let after_present = if do_delete {
            matches!(client.get(service, account), Ok(Some(_)))
        } else {
            matches!(get_res, Ok(Some(_)))
        };
        let mut w = BinWriter::with_capacity(128);
        w.map(|m| {
            m.key("set_status").i64(i64::from(set_st));
            m.key("get_status").i64(i64::from(get_st));
            m.key("value_len").i64(got_len);
            m.key("matches").bool(matches);
            m.key("delete_status")
                .i64(i64::from(status_code_val(&del_res)));
            m.key("deleted").bool(*del_res.as_ref().unwrap_or(&false));
            m.key("after_present").bool(after_present);
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("secure_store_probe", &payload);
    }

    pub(super) fn cmd_system_env_probe(&mut self) {
        let Some(env) = self.direct_env else { return };
        // SAFETY: `env` is live for this synchronous owner-thread call.
        let Some(client) =
            (unsafe { DirectSystemEnvClient::from_env(env, Arc::clone(&self.local_async)) })
        else {
            self.push_status("system_env_probe", NvModStatus::Unsupported);
            return;
        };
        let theme_res = client.get_theme();
        let locale_res = client.get_locale();
        let mut w = BinWriter::with_capacity(192);
        w.map(|m| {
            m.key("theme_status")
                .i64(i64::from(status_code_val(&theme_res)));
            if let Ok(t) = theme_res {
                m.key("color_scheme").i64(i64::from(t.color_scheme.as_u8()));
                m.key("contrast").i64(i64::from(t.contrast.as_u8()));
                m.key("reduced_motion").bool(t.reduced_motion);
                m.key("reduced_transparency").bool(t.reduced_transparency);
                m.key("accent_rgba").i64(i64::from(t.accent_rgba));
                m.key("font_scale_x1000").i64(i64::from(t.font_scale_x1000));
                m.key("scale_factor_x100").i64(i64::from(t.scale_factor_x100));
            }
            m.key("locale_status")
                .i64(i64::from(status_code_val(&locale_res)));
            if let Ok(l) = &locale_res {
                m.key("tag").str(&l.tag);
                m.key("language").str(&l.language);
                m.key("region").str(&l.region);
                m.key("text_direction")
                    .i64(i64::from(text_direction_u8(l.text_direction)));
                m.key("uses_24h_clock").bool(l.uses_24h_clock);
                m.key("timezone").str(&l.timezone);
            }
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("system_env_probe", &payload);
    }
}
