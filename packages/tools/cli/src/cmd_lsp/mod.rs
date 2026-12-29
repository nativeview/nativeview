//! `nv lsp` — thin CLI entrypoint over the canonical [`nativeview_lsp::run_stdio`] server.

use clap::Args as ClapArgs;

#[derive(ClapArgs, Debug, Default, Clone)]
pub(crate) struct Args {
    /// Communicate over standard input/output (default transport; accepted for editor compatibility).
    #[arg(long, default_value_t = false)]
    pub(crate) stdio: bool,
}

/// Runs `nv lsp` on process stdin/stdout via the canonical `nativeview-lsp` stdio server.
pub(crate) fn run(_args: Args) -> i32 {
    nativeview_lsp::run_stdio()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct LspCli {
        #[command(flatten)]
        args: Args,
    }

    #[test]
    fn accepts_optional_stdio_flag() {
        let default_args = LspCli::try_parse_from(["nv-lsp"]).expect("default args");
        assert!(!default_args.args.stdio);

        let stdio_args = LspCli::try_parse_from(["nv-lsp", "--stdio"]).expect("--stdio flag");
        assert!(stdio_args.args.stdio);
    }
}
