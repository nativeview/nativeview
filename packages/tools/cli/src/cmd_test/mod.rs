//! `nv test` — unified UI & driver test runner composed directly over `nativeview-test-driver`,
//! `cargo_env` manifest discovery, and `nv dev` live DevTools sessions.

mod cargo;
mod live;

use nativeview_abi::ColorScheme;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Args as ClapArgs;
use nativeview_test_driver::protocol::{DriverClient, DriverSpec, run_spec_headless};
use nativeview_test_driver::suite::{
    DriverConfig, SuiteSummary, TestStatus, format_viewport, matches_filter, parse_polarity,
    parse_viewport,
};
use serde::Serialize;

const DEFAULT_VIEWPORT: &str = "800x600";

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct Args {
    /// Optional app directory or Cargo.toml path (defaults to current directory).
    #[arg(value_name = "PATH")]
    pub(crate) path: Option<PathBuf>,
    /// Cargo package name to test (also used to disambiguate running `nv dev` sessions).
    #[arg(long, short = 'p')]
    pub(crate) package: Option<String>,
    /// Filter test names by substring pattern (must not begin with `-`).
    #[arg(long, short = 'f')]
    pub(crate) filter: Option<String>,
    /// Driver transport: `headless` (default), `live` (running `nv dev` host), or `socket:<host:port>`.
    #[arg(long, default_value = "headless", value_name = "DRIVER")]
    pub(crate) driver: String,
    /// Target connected host id or kind when using `--driver live` (e.g. `skia`, `web`, `ws-1`).
    #[arg(long)]
    pub(crate) host: Option<String>,
    /// Logical viewport `<width>x<height>` or `<width>x<height>@<scale>` (default `800x600`; not allowed with `--driver live`).
    #[arg(long, value_name = "WxH")]
    pub(crate) viewport: Option<String>,
    /// Color scheme polarity (`light` or `dark`; default `light`; not allowed with `--driver live`).
    #[arg(long, value_name = "POLARITY")]
    pub(crate) polarity: Option<String>,
    /// Maximum execution or socket wait time in seconds (must be >= 1).
    #[arg(long, default_value_t = 60, value_name = "SECS")]
    pub(crate) timeout: u64,
    /// Declarative JSON driver specification (`nativeview_test_driver::protocol::DriverSpec`).
    #[arg(long, value_name = "SPEC_JSON")]
    pub(crate) spec: Option<PathBuf>,
    /// Prebuilt test runner executable instead of invoking `cargo test`.
    #[arg(long, value_name = "EXE")]
    pub(crate) runner: Option<PathBuf>,
    /// List discovered tests without executing them.
    #[arg(long, default_value_t = false)]
    pub(crate) list: bool,
    /// Emit machine-readable JSON output.
    #[arg(long, default_value_t = false)]
    pub(crate) json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DriverMode {
    Headless,
    Live,
    Socket(String),
}

impl DriverMode {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("headless") {
            return Ok(Self::Headless);
        }
        if trimmed.eq_ignore_ascii_case("live") {
            return Ok(Self::Live);
        }
        if let Some(addr) = trimmed
            .strip_prefix("socket:")
            .or_else(|| trimmed.strip_prefix("tcp://"))
        {
            let addr = addr.trim();
            if addr.is_empty() {
                return Err(format!(
                    "invalid --driver '{raw}': expected host:port after prefix"
                ));
            }
            return Ok(Self::Socket(addr.to_owned()));
        }
        Err(format!(
            "invalid --driver '{raw}': expected 'headless', 'live', or 'socket:<host:port>'"
        ))
    }

    fn mode_label(&self) -> &'static str {
        match self {
            Self::Headless => "headless",
            Self::Live => "live",
            Self::Socket(_) => "socket",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedTestConfig {
    pub(crate) mode: DriverMode,
    pub(crate) driver_config: DriverConfig,
    pub(crate) timeout: Duration,
}

impl ResolvedTestConfig {
    pub(crate) fn from_args(args: &Args) -> Result<Self, String> {
        let mode = DriverMode::parse(&args.driver)?;
        if let Some(raw_filter) = args.filter.as_deref().map(str::trim).filter(|s| !s.is_empty())
            && raw_filter.starts_with('-')
        {
            return Err(format!(
                "invalid --filter '{raw_filter}': filter pattern must not start with '-'"
            ));
        }
        if mode == DriverMode::Live && (args.viewport.is_some() || args.polarity.is_some()) {
            return Err(
                "--viewport and --polarity cannot be overridden on `--driver live` (the running host owns its viewport and appearance)"
                    .to_owned(),
            );
        }
        let viewport = parse_viewport(args.viewport.as_deref().unwrap_or(DEFAULT_VIEWPORT))?;
        let polarity = match args.polarity.as_deref() {
            Some(raw) => parse_polarity(raw)?,
            None => ColorScheme::Light,
        };
        if args.timeout == 0 {
            return Err("invalid --timeout 0: timeout must be at least 1 second".to_owned());
        }
        if args.host.is_some() && mode != DriverMode::Live {
            return Err("--host is only supported together with `--driver live`".to_owned());
        }
        if args.runner.is_some() && (args.spec.is_some() || mode != DriverMode::Headless) {
            return Err(
                "--runner cannot be combined with `--spec` or non-headless `--driver`".to_owned(),
            );
        }
        Ok(Self {
            mode,
            driver_config: DriverConfig {
                viewport,
                polarity,
                text_scale: 1.0,
            },
            timeout: Duration::from_secs(args.timeout),
        })
    }
}

#[derive(Serialize)]
struct ListReport<'a> {
    mode: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    viewport: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    polarity: Option<ColorScheme>,
    total: usize,
    tests: Vec<String>,
}

pub(crate) fn run(args: Args) -> Result<bool, String> {
    let resolved = ResolvedTestConfig::from_args(&args)?;
    let filter = args
        .filter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if args.list {
        let (mode_label, tests) = list_tests(&args, &resolved, filter)?;
        emit_list(mode_label, &resolved, tests, args.json)?;
        return Ok(true);
    }

    let summary = execute_tests(&args, &resolved, filter)?;
    emit_summary(&summary, args.json)?;
    Ok(summary.all_passed())
}

fn load_spec(path: &Path) -> Result<DriverSpec, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read test spec '{}': {e}", path.display()))?;
    serde_json::from_str(&raw)
        .map_err(|e| format!("failed to parse test spec '{}': {e}", path.display()))
}

fn list_tests(
    args: &Args,
    resolved: &ResolvedTestConfig,
    filter: Option<&str>,
) -> Result<(&'static str, Vec<String>), String> {
    if let Some(spec_path) = args.spec.as_deref() {
        let spec = load_spec(spec_path)?;
        let names = spec
            .cases
            .into_iter()
            .map(|c| c.name)
            .filter(|name| matches_filter(name, filter))
            .collect();
        return Ok((resolved.mode.mode_label(), names));
    }

    match &resolved.mode {
        DriverMode::Headless => {
            let names = cargo::list_cargo_or_runner_tests(args, resolved, filter)?;
            Ok(("cargo", names))
        }
        DriverMode::Socket(addr) => {
            let mut client = DriverClient::connect(addr, resolved.timeout)?;
            let listed = client.list()?;
            client.close();
            let filtered = listed
                .into_iter()
                .filter(|name| matches_filter(name, filter))
                .collect();
            Ok(("socket", filtered))
        }
        DriverMode::Live => {
            let names = live::list_live_checks(filter);
            Ok(("live", names))
        }
    }
}

fn execute_tests(
    args: &Args,
    resolved: &ResolvedTestConfig,
    filter: Option<&str>,
) -> Result<SuiteSummary, String> {
    if let Some(spec_path) = args.spec.as_deref() {
        let spec = load_spec(spec_path)?;
        return match &resolved.mode {
            DriverMode::Headless => run_spec_headless(&spec, resolved.driver_config, filter),
            DriverMode::Socket(addr) => live::run_socket_spec(addr, &spec, resolved, filter),
            DriverMode::Live => live::run_live_spec(args, &spec, resolved, filter),
        };
    }

    match &resolved.mode {
        DriverMode::Headless => cargo::run_cargo_or_runner_tests(args, resolved, filter),
        DriverMode::Socket(addr) => {
            let mut client = DriverClient::connect(addr, resolved.timeout)?;
            let summary = client.run_suite(
                filter.map(str::to_owned),
                Some(format_viewport(resolved.driver_config.viewport)),
                Some(resolved.driver_config.polarity),
            )?;
            client.close();
            Ok(summary)
        }
        DriverMode::Live => live::run_live_default_checks(args, resolved, filter),
    }
}

fn emit_list(
    mode: &str,
    resolved: &ResolvedTestConfig,
    tests: Vec<String>,
    json: bool,
) -> Result<(), String> {
    if json {
        let is_live = resolved.mode == DriverMode::Live;
        let payload = ListReport {
            mode,
            viewport: (!is_live).then(|| format_viewport(resolved.driver_config.viewport)),
            polarity: (!is_live).then_some(resolved.driver_config.polarity),
            total: tests.len(),
            tests,
        };
        let encoded = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        println!("{encoded}");
    } else if tests.is_empty() {
        println!("0 tests found");
    } else {
        for name in tests {
            println!("{name}");
        }
    }
    Ok(())
}

fn emit_summary(summary: &SuiteSummary, json: bool) -> Result<(), String> {
    if json {
        let encoded = serde_json::to_string_pretty(summary).map_err(|e| e.to_string())?;
        println!("{encoded}");
        return Ok(());
    }

    match summary.polarity {
        Some(polarity) => println!(
            "nv test [{}] viewport={} polarity={}",
            summary.mode, summary.viewport, polarity.as_str()
        ),
        None => println!("nv test [{}] viewport={}", summary.mode, summary.viewport),
    }
    for case in &summary.tests {
        let tag = match case.status {
            TestStatus::Passed => "PASS",
            TestStatus::Failed => "FAIL",
            TestStatus::Skipped => "SKIP",
        };
        println!("  {tag}  {} ({}ms)", case.name, case.duration_ms);
        if let Some(msg) = &case.message
            && case.status == TestStatus::Failed
        {
            for line in msg.lines().take(8) {
                println!("        {line}");
            }
        }
    }
    println!(
        "\nSummary: {} passed, {} failed, {} skipped ({} total) in {}ms",
        summary.passed, summary.failed, summary.skipped, summary.total, summary.duration_ms
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct TestCli {
        #[command(flatten)]
        args: Args,
    }

    #[test]
    fn parses_all_cli_flags_and_rejects_malformed_configs() {
        let parsed = TestCli::try_parse_from([
            "nv-test",
            "examples/demo",
            "-p",
            "demo-app",
            "--filter",
            "button",
            "--driver",
            "socket:127.0.0.1:4100",
            "--viewport",
            "390x844@2",
            "--polarity",
            "dark",
            "--timeout",
            "15",
            "--json",
            "--list",
        ])
        .expect("parse valid args");

        let cfg = ResolvedTestConfig::from_args(&parsed.args).expect("validate config");
        assert_eq!(cfg.mode, DriverMode::Socket("127.0.0.1:4100".to_owned()));
        assert_eq!(cfg.driver_config.viewport.width, 390.0);
        assert_eq!(cfg.driver_config.viewport.height, 844.0);
        assert_eq!(cfg.driver_config.viewport.scale_factor, 2.0);
        assert_eq!(cfg.driver_config.polarity, ColorScheme::Dark);
        assert_eq!(cfg.timeout, Duration::from_secs(15));
        assert!(parsed.args.json);
        assert!(parsed.args.list);

        let bad_cases: &[&[&str]] = &[
            &["nv-test", "--viewport", "800"],
            &["nv-test", "--timeout", "0"],
            &["nv-test", "--polarity", "neon"],
            &["nv-test", "--driver", "socket:"],
            &["nv-test", "--host", "skia-1"],
            &["nv-test", "--filter=-v"],
            &["nv-test", "--filter=--ignored"],
            &["nv-test", "--driver", "live", "--viewport", "390x844"],
            &["nv-test", "--driver", "live", "--polarity", "dark"],
        ];
        for bad_args in bad_cases {
            let parsed = TestCli::try_parse_from(*bad_args).expect("clap parse");
            assert!(
                ResolvedTestConfig::from_args(&parsed.args).is_err(),
                "expected config rejection for {bad_args:?}"
            );
        }
    }
}
