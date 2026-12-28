//! Human-readable CLI printers for Slice 3 `nv debug` responses (`Reactivity`, `A11y`, `Timeline`).

use nativeview_engine::devtools::{
    A11yAuditSnapshot, DevToolsPluginMeta, PluginValue, ReactiveGraphWire, TimelineSnapshot,
};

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
            println!("  [{}] #{} {} — {}", i.severity.as_str(), i.node_id.raw(), i.code, i.message);
        }
    }
    println!("Semantic Tree:");
    for n in &a.nodes {
        let indent = "  ".repeat(usize::from(n.depth));
        print!("  {indent}#{} [{}", n.node_id.raw(), n.role);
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
        t.time_control.elapsed_ms.raw(),
        t.animations.len(),
        t.flushes.len()
    );
    for a in &t.animations {
        println!(
            "  anim #{} {:?}  {:.2} -> {:.2} ({:.0}% settled={})",
            a.node_id.raw(),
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

pub(crate) fn print_plugin_list(list: &[DevToolsPluginMeta]) {
    if list.is_empty() {
        println!("No DevTools plugins registered.");
        return;
    }
    println!("DevTools Plugins ({}):", list.len());
    for p in list {
        println!(
            "  {}  title={:?}  category={}  ui={}  node_inspector={}",
            p.id, p.title, p.category, p.has_ui, p.has_node_inspector
        );
        for a in &p.actions {
            let params: Vec<String> = a
                .params
                .iter()
                .map(|pr| {
                    if pr.required {
                        format!("{}:{}", pr.name, pr.kind)
                    } else {
                        format!("{}?:{}", pr.name, pr.kind)
                    }
                })
                .collect();
            println!("    action {}({}) — {}", a.name, params.join(", "), a.description);
        }
    }
}

pub(crate) fn print_plugin_data(plugin_id: &str, value: &PluginValue) {
    println!("Plugin `{plugin_id}`:");
    print_plugin_value(value, 1);
}

fn print_plugin_value(v: &PluginValue, indent: usize) {
    let pad = "  ".repeat(indent);
    match v {
        PluginValue::Null => println!("{pad}null"),
        PluginValue::Bool(b) => println!("{pad}{b}"),
        PluginValue::Int(i) => println!("{pad}{i}"),
        PluginValue::Float(f) => println!("{pad}{f}"),
        PluginValue::Str(s) => println!("{pad}{s:?}"),
        PluginValue::List(items) => {
            if items.is_empty() {
                println!("{pad}[]");
            } else {
                for item in items {
                    match item {
                        PluginValue::Map(_) | PluginValue::List(_) => {
                            println!("{pad}-");
                            print_plugin_value(item, indent + 1);
                        }
                        other => println!("{pad}- {}", format_scalar(other)),
                    }
                }
            }
        }
        PluginValue::Map(entries) => {
            if entries.is_empty() {
                println!("{pad}{{}}");
            } else {
                for (k, val) in entries {
                    match val {
                        PluginValue::Map(_) | PluginValue::List(_) => {
                            println!("{pad}{k}:");
                            print_plugin_value(val, indent + 1);
                        }
                        other => println!("{pad}{k}: {}", format_scalar(other)),
                    }
                }
            }
        }
    }
}

fn format_scalar(v: &PluginValue) -> String {
    match v {
        PluginValue::Null => "null".to_owned(),
        PluginValue::Bool(b) => b.to_string(),
        PluginValue::Int(i) => i.to_string(),
        PluginValue::Float(f) => format!("{f}"),
        PluginValue::Str(s) => format!("{s:?}"),
        PluginValue::List(_) => "[...]".to_owned(),
        PluginValue::Map(_) => "{...}".to_owned(),
    }
}
