//! Run app-owned headless fixtures. Never accept an empty or partial verification run.
use nativeview_test_driver::verify::{Report, matrix};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(clap::Args)]
pub(crate) struct Args {
    /// Directory containing the app manifest and examples/nv_verify.rs.
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Use a prebuilt fixture executable instead of cargo run --example nv_verify.
    #[arg(long)]
    runner: Option<PathBuf>,
    /// Require and report only these routes. Repeat for more than one.
    #[arg(long)]
    route: Vec<String>,
    /// Emit the validated matrix as JSON.
    #[arg(long)]
    json: bool,
}

fn validate(reports: &[Report], routes: &[String]) -> Result<(), String> {
    let mut cells = BTreeMap::new();
    for r in reports {
        if r.route.trim().is_empty() {
            return Err("Empty route name".into());
        }
        let set = cells
            .entry(r.route.as_str())
            .or_insert_with(std::collections::BTreeSet::new);
        if !set.insert((r.width, r.dark, r.text_percent)) {
            return Err(format!("Duplicate case for {}", r.route));
        }
    }
    if cells.is_empty() {
        return Err("Runner returned no routes".into());
    }
    for path in routes {
        if !cells.contains_key(path.as_str()) {
            return Err(format!("Missing requested route {path}"));
        }
    }
    let expected = matrix().collect();
    for (name, actual) in cells {
        if actual != expected {
            return Err(format!(
                "Incomplete or unexpected viewport, theme or text scale for {name}"
            ));
        }
    }
    Ok(())
}

pub(crate) fn run(args: Args) -> Result<bool, String> {
    let mut cmd = if let Some(exe) = args.runner {
        if exe.components().count() == 1 {
            Command::new(exe)
        } else {
            Command::new(
                exe.canonicalize()
                    .map_err(|e| format!("{}: {e}", exe.display()))?,
            )
        }
    } else {
        let mut cargo = Command::new("cargo");
        cargo.args(["run", "--quiet", "--example", "nv_verify"]);
        cargo
    };
    let output = cmd
        .current_dir(args.path)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("Cannot run verification fixtures: {e}"))?;
    if !output.status.success() {
        return Err(format!("Verification runner failed ({})", output.status));
    }
    let mut reports: Vec<Report> = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Expected nativeview_test_driver::verify::emit output: {e}"))?;
    validate(&reports, &args.route)?;
    reports.retain(|r| args.route.is_empty() || args.route.contains(&r.route));
    if args.json {
        println!(
            "{}",
            serde_json::to_string(&reports).map_err(|e| e.to_string())?
        )
    } else {
        for r in &reports {
            println!(
                "{}  {}px  {}  {}% text  {:.1}px shift  {}ms response  {} focus stops",
                r.route,
                r.width,
                if r.dark { "dark" } else { "light" },
                r.text_percent,
                r.max_shift_px,
                r.max_response_ms,
                r.focus_order.len()
            );
            for issue in &r.issues {
                println!("  #{} [{}] {}", issue.node, issue.code, issue.message)
            }
        }
    }
    Ok(reports.iter().all(|r| r.issues.is_empty()))
}
