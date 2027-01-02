//! Zed editor extension connecting Rust buffers to `nativeview-lsp`.
//!
//! Runs inside Zed's WASI sandbox and resolves the server exclusively through
//! Zed's host-bridged APIs (`LspSettings::for_worktree`, `worktree.which`,
//! and `zed::current_platform`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use zed_extension_api::settings::LspSettings;
use zed_extension_api::{self as zed, Command, LanguageServerId, Os, Result, Worktree};

struct NativeViewExtension;

impl NativeViewExtension {
    fn merged_env(
        worktree: &Worktree,
        extra_env: Option<std::collections::HashMap<String, String>>,
    ) -> Vec<(String, String)> {
        let mut env = worktree.shell_env();
        if let Some(overrides) = extra_env {
            for (key, value) in overrides {
                if let Some(slot) = env.iter_mut().find(|(k, _)| *k == key) {
                    slot.1 = value;
                } else {
                    env.push((key, value));
                }
            }
        }
        env
    }

    fn resolve_on_path(worktree: &Worktree) -> Option<String> {
        let (os, _arch) = zed::current_platform();
        match os {
            Os::Windows => worktree
                .which("nativeview-lsp.exe")
                .or_else(|| worktree.which("nativeview-lsp")),
            Os::Mac | Os::Linux => worktree.which("nativeview-lsp"),
        }
    }
}

impl zed::Extension for NativeViewExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Command> {
        let lsp_settings = LspSettings::for_worktree(language_server_id.as_ref(), worktree).ok();
        let binary_settings = lsp_settings.and_then(|s| s.binary);
        let extra_args = binary_settings
            .as_ref()
            .and_then(|b| b.arguments.clone())
            .unwrap_or_default();
        let env = Self::merged_env(
            worktree,
            binary_settings.as_ref().and_then(|b| b.env.clone()),
        );

        if let Some(path) = binary_settings.and_then(|b| b.path) {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                return Ok(Command {
                    command: trimmed.to_owned(),
                    args: extra_args,
                    env,
                });
            }
        }

        if let Some(path) = Self::resolve_on_path(worktree) {
            return Ok(Command {
                command: path,
                args: extra_args,
                env,
            });
        }

        Err(String::from(
            "NativeView LSP (`nativeview-lsp`) was not found on PATH. \
             Install `nativeview-lsp` (`cargo install nativeview-lsp`) or configure \
             `lsp.nativeview-lsp.binary.path` in Zed settings.",
        ))
    }
}

zed::register_extension!(NativeViewExtension);
