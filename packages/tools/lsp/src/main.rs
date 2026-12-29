//! NativeView language server binary entrypoint (thin wrapper over [`nativeview_lsp::run_stdio`]).

use std::process::ExitCode;

fn main() -> ExitCode {
    let code = nativeview_lsp::run_stdio();
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
