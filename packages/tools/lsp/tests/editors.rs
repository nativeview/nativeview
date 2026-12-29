//! Automated validation for packaged VS Code, Zed, and Neovim editor extensions and
//! live stdio LSP `initialize` / `initialized` / `shutdown` / `exit` handshake parity.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

fn editors_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("editors")
}

fn read_editor_file(rel: &str) -> String {
    let path = editors_dir().join(rel);
    fs::read_to_string(&path).expect("editor fixture file should exist and be readable")
}

/// Ensures a spawned `nativeview-lsp` child process is always killed and reaped even if
/// an assertion panics mid-test.
struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self(Some(child))
    }

    fn as_mut(&mut self) -> &mut Child {
        self.0.as_mut().expect("child still owned by guard")
    }

    fn wait_with_output(mut self) -> std::io::Result<std::process::Output> {
        self.0
            .take()
            .expect("child still owned by guard")
            .wait_with_output()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn parse_simple_toml(raw: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current = trimmed[1..trimmed.len() - 1].trim().to_owned();
            sections.entry(current.clone()).or_default();
            continue;
        }
        let (k, v) = trimmed
            .split_once('=')
            .expect("TOML key = value line expected");
        sections
            .entry(current.clone())
            .or_default()
            .insert(k.trim().to_owned(), v.trim().to_owned());
    }
    sections
}

#[test]
fn vscode_manifests_grammar_and_client_are_valid_and_consistent() {
    let pkg_raw = read_editor_file("vscode/package.json");
    assert!(
        !pkg_raw.contains("nv lsp"),
        "package.json must not reference nonexistent `nv lsp` subcommand"
    );
    let pkg: Value = serde_json::from_str(&pkg_raw).expect("valid package.json");
    assert_eq!(pkg["publisher"], "nativeview");
    assert_eq!(pkg["main"], "./out/extension.js");
    assert!(
        pkg["activationEvents"]
            .as_array()
            .expect("activationEvents")
            .iter()
            .any(|v| v == "onLanguage:rust")
    );

    let props = pkg["contributes"]["configuration"]["properties"]
        .as_object()
        .expect("configuration.properties");
    for required in [
        "nativeview.lsp.enable",
        "nativeview.lsp.path",
        "nativeview.lsp.args",
        "nativeview.lsp.trace.server",
    ] {
        assert!(props.contains_key(required), "missing config `{required}`");
    }

    let commands = pkg["contributes"]["commands"]
        .as_array()
        .expect("commands");
    assert!(
        commands
            .iter()
            .any(|c| c["command"] == "nativeview.lsp.restart")
    );
    assert!(
        commands
            .iter()
            .any(|c| c["command"] == "nativeview.lsp.status")
    );

    let grammars = pkg["contributes"]["grammars"]
        .as_array()
        .expect("grammars");
    assert_eq!(grammars.len(), 1);
    assert_eq!(grammars[0]["path"], "./syntaxes/injection.tmLanguage.json");
    assert_eq!(grammars[0]["injectTo"], json!(["source.rust"]));

    let tsconfig: Value = serde_json::from_str(&read_editor_file("vscode/tsconfig.json"))
        .expect("valid tsconfig.json");
    assert_eq!(tsconfig["compilerOptions"]["outDir"], "out");
    assert_eq!(tsconfig["compilerOptions"]["rootDir"], "src");

    let grammar: Value =
        serde_json::from_str(&read_editor_file("vscode/syntaxes/injection.tmLanguage.json"))
            .expect("valid injection.tmLanguage.json");
    assert_eq!(grammar["scopeName"], "source.rust.nativeview.injection");
    let repo = grammar["repository"].as_object().expect("repository");
    for key in [
        "rust-comments",
        "balanced-attr-nested",
        "balanced-class-value",
        "nativeview-attributes",
        "tw-macro",
        "view-macro",
        "recipe-macro",
        "class-tokens",
    ] {
        assert!(repo.contains_key(key), "grammar missing repository `{key}`");
    }
    let tw_patterns = repo["tw-macro"]["patterns"]
        .as_array()
        .expect("tw-macro patterns for (), [], {}");
    assert_eq!(
        tw_patterns.len(),
        3,
        "tw! grammar should support (), [], and {{}} delimiters"
    );

    let ts = read_editor_file("vscode/src/extension.ts");
    assert!(ts.contains("vscode-languageclient/node"));
    assert!(ts.contains("nativeview-lsp"));
    assert!(ts.contains("const CLIENT_ID = \"nativeview.lsp\""));
    assert!(ts.contains("scheme: \"untitled\""));
    assert!(ts.contains("enqueueLifecycle"));
    assert!(ts.contains(".endsWith(\".exe\")"));
    assert!(ts.contains("nativeview.lsp.restart"));
    assert!(ts.contains("nativeview.lsp.status"));
    assert!(
        !ts.contains("nv lsp") && !ts.contains("findOnPath(\"nv\")"),
        "VS Code extension must not fall back to nonexistent `nv lsp`"
    );
    assert!(!read_editor_file("vscode/.vscodeignore").is_empty());
    let readme = read_editor_file("vscode/README.md");
    assert!(!readme.is_empty() && !readme.contains("nv lsp"));
}

#[test]
fn zed_extension_manifest_and_source_match_nativeview_lsp() {
    let ext = parse_simple_toml(&read_editor_file("zed/extension.toml"));
    let root = ext.get("").expect("root section in extension.toml");
    assert_eq!(root.get("id").map(String::as_str), Some("\"nativeview\""));
    assert_eq!(root.get("schema_version").map(String::as_str), Some("1"));

    let ls = ext
        .get("language_servers.nativeview-lsp")
        .expect("language_servers.nativeview-lsp section");
    assert_eq!(
        ls.get("languages").map(String::as_str),
        Some("[\"Rust\"]")
    );

    let cargo = parse_simple_toml(&read_editor_file("zed/Cargo.toml"));
    assert!(cargo.contains_key("workspace"), "zed crate must stay standalone");
    assert_eq!(
        cargo
            .get("lib")
            .and_then(|s| s.get("crate-type"))
            .map(String::as_str),
        Some("[\"cdylib\"]")
    );

    let rs = read_editor_file("zed/src/lib.rs");
    assert!(rs.contains("zed_extension_api"));
    assert!(rs.contains("language_server_command"));
    assert!(rs.contains("LspSettings::for_worktree"));
    assert!(rs.contains("zed::current_platform"));
    assert!(rs.contains("worktree.which"));
    assert!(rs.contains("nativeview-lsp"));
    assert!(
        !rs.contains("std::fs") && !rs.contains(".is_file("),
        "Zed WASI extension must not probe host filesystem via std::fs / Path::is_file"
    );
    assert!(
        !rs.contains("nv lsp") && !rs.contains("which(\"nv\")"),
        "Zed extension must not fall back to nonexistent `nv lsp`"
    );
    assert!(!rs.contains(".unwrap("), "no .unwrap() in zed extension");
    assert!(!rs.contains(".expect("), "no .expect() in zed extension");
    assert!(!rs.contains("panic!("), "no panic!() in zed extension");
    let readme = read_editor_file("zed/README.md");
    assert!(!readme.is_empty() && !readme.contains("nv lsp"));
}

#[test]
fn neovim_plugin_files_are_present_and_parse_cleanly() {
    let lsp_spec = read_editor_file("neovim/lsp/nativeview.lua");
    let init_lua = read_editor_file("neovim/lua/nativeview/init.lua");
    let plugin_lua = read_editor_file("neovim/plugin/nativeview.lua");
    let readme = read_editor_file("neovim/README.md");

    assert!(lsp_spec.contains("filetypes = { \"rust\" }"));
    assert!(lsp_spec.contains("nativeview.toml"));
    assert!(lsp_spec.contains("Cargo.toml"));
    assert!(lsp_spec.contains("workspace_required = false"));
    assert!(lsp_spec.contains("make_cmd"));
    assert!(
        !lsp_spec.contains("single_file_support"),
        "Neovim 0.11+ lsp spec should not use obsolete single_file_support"
    );

    assert!(init_lua.contains("nativeview.toml"));
    assert!(init_lua.contains("vim.lsp.config"));
    assert!(init_lua.contains("vim.lsp.enable"));
    assert!(init_lua.contains("vim.lsp.start"));
    assert!(init_lua.contains("vim.lsp.rpc.start"));
    assert!(init_lua.contains("M.make_cmd"));
    assert!(init_lua.contains("nativeview-lsp"));
    assert!(init_lua.contains("NativeViewLspRestart"));
    assert!(init_lua.contains("NativeViewLspInfo"));
    assert!(
        !init_lua.contains("single_file_support"),
        "Neovim 0.11+ setup should not set obsolete single_file_support"
    );
    assert!(
        !init_lua.contains("is_executable(\"nv\")") && !init_lua.contains("\"nv\", \"lsp\""),
        "Neovim plugin must not fall back to nonexistent `nv lsp`"
    );

    assert!(plugin_lua.contains("loaded_nativeview"));
    assert!(readme.contains("lazy.nvim"));
    assert!(readme.contains("vim.pack"));
    assert!(readme.contains("packages/tools/lsp/editors/neovim"));
    assert!(!readme.contains("nv lsp"));

    // Verify Lua syntax with `luac -p` whenever available in PATH.
    if let Ok(status) = Command::new("luac").arg("-v").output()
        && status.status.success()
    {
        for rel in [
            "neovim/lsp/nativeview.lua",
            "neovim/lua/nativeview/init.lua",
            "neovim/plugin/nativeview.lua",
        ] {
            let path = editors_dir().join(rel);
            let out = Command::new("luac")
                .args(["-p", path.to_str().expect("utf8 path")])
                .output()
                .expect("run luac -p");
            assert!(
                out.status.success(),
                "luac -p failed on {rel}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

#[test]
fn stdio_lsp_initialize_initialized_shutdown_exit_handshake() {
    let mut child = ChildGuard::new(
        Command::new(env!("CARGO_BIN_EXE_nativeview-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn nativeview-lsp"),
    );
    let mut stdin = child.as_mut().stdin.take().expect("stdin");

    let msgs = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "processId": null,
                "rootUri": "file:///workspace",
                "capabilities": {}
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "method": "initialized",
            "params": {}
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "shutdown"
        }),
        json!({
            "jsonrpc": "2.0",
            "method": "exit"
        }),
    ];

    for msg in &msgs {
        let body = msg.to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).expect("write frame");
    }
    drop(stdin);

    let output = child.wait_with_output().expect("wait nativeview-lsp");
    assert_eq!(output.status.code(), Some(0));

    let mut data = &output.stdout[..];
    let mut responses = Vec::new();
    while !data.is_empty() {
        let mut line = String::new();
        data.read_line(&mut line).expect("read header");
        let n: usize = line
            .trim()
            .strip_prefix("Content-Length: ")
            .expect("Content-Length header")
            .parse()
            .expect("length integer");
        let mut bytes = vec![0u8; n + 2];
        data.read_exact(&mut bytes).expect("read body");
        assert_eq!(&bytes[..2], b"\r\n");
        responses.push(serde_json::from_slice::<Value>(&bytes[2..]).expect("valid json"));
    }

    // Exactly 2 responses (`initialize` and `shutdown`); `initialized` notification gets no reply.
    assert_eq!(responses.len(), 2, "unexpected responses: {responses:?}");
    let caps = &responses[0]["result"]["capabilities"];
    assert_eq!(caps["positionEncoding"], "utf-16");
    assert_eq!(caps["textDocumentSync"], 1);
    assert_eq!(caps["hoverProvider"], true);
    assert_eq!(caps["colorProvider"], true);
    assert_eq!(caps["codeActionProvider"], true);
    assert_eq!(responses[1]["id"], 2);
    assert!(responses[1]["result"].is_null());
}
