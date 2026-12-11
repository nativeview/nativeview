//! Human-readable CLI printers for Slice 3 `nv debug` responses (`Reactivity`, `A11y`, `Timeline`).

use nativeview_engine::devtools::{A11yAuditSnapshot, ReactiveGraphWire, TimelineSnapshot};

pub(crate) fn print_reactivity(g: &ReactiveGraphWire) {
    println!(
        "Reactivity: signals={}  memos={}  effects={}  total_flushes={}",
        g.signals.len(),
        g.memos.len(),
        g.effects.len(),
        g.total_flushes
    );
    for e in &g.effects {
        let deps: Vec<String> = e.deps.iter().map(|d| d.display_label()).collect();
        let dep_str = if deps.is_empty() {
            "(static)".to_owned()
        } else {
            deps.join(" + ")
        };
        let node_str = e
            .target_node
            .map(|id| format!(" -> Node #{id}"))
            .unwrap_or_default();
        println!(
            "  {dep_str} -> Effect #{} (runs={}, dirty={}){node_str}",
            e.index, e.run_count, e.dirty
        );
    }
    if !g.flushes.is_empty() {
        println!("Recent flushes ({}):", g.flushes.len());
        for f in g.flushes.iter().rev().take(10) {
            let causes = if f.triggered_by.is_empty() {
                "mount".to_owned()
            } else {
                f.triggered_by
                    .iter()
                    .map(|d| d.display_label())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            println!(
                "  #{}  effects={}  passes={}  {}us  cycle={}  by=[{}]",
                f.seq, f.effects_run, f.passes, f.duration_us, f.cycle_detected, causes
            );
        }
    }
}

pub(crate) fn print_a11y_audit(a: &A11yAuditSnapshot) {
    println!(
        "A11y Audit: nodes={}  errors={}  warnings={}",
        a.nodes.len(),
        a.error_count,
        a.warning_count
    );
    if !a.issues.is_empty() {
        println!("Issues:");
        for i in &a.issues {
            println!("  [{}] #{} {} — {}", i.severity.as_str(), i.node_id, i.code, i.message);
        }
    }
    println!("Semantic Tree:");
    for n in &a.nodes {
        let indent = "  ".repeat(usize::from(n.depth));
        print!("  {indent}#{} [{}", n.node_id, n.role);
        if let Some(lvl) = n.level {
            print!(" h{lvl}");
        }
        print!("]");
        if !n.name.is_empty() {
            print!(" {:?}", n.name);
        }
        if n.focusable {
            print!(" focusable");
        }
        if n.disabled {
            print!(" disabled");
        }
        if !n.states.is_empty() {
            print!(" ({})", n.states.join(", "));
        }
        println!();
    }
}

pub(crate) fn print_timeline(t: &TimelineSnapshot) {
    println!(
        "Timeline: paused={}  scale={:.2}x  elapsed={:.1}ms  animations={}  flushes={}",
        t.time_control.paused,
        t.time_control.time_scale,
        t.time_control.elapsed_ms,
        t.animations.len(),
        t.flushes.len()
    );
    for a in &t.animations {
        println!(
            "  anim #{} {:?}  {:.2} -> {:.2} ({:.0}% settled={})",
            a.node_id,
            a.label,
            a.current_value,
            a.target_value,
            a.progress * 100.0,
            a.settled
        );
    }
    for f in t.flushes.iter().rev().take(10) {
        println!(
            "  flush #{}  effects={}  passes={}  {}us",
            f.seq, f.effects_run, f.passes, f.duration_us
        );
    }
}
