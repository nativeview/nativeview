//! Android Kotlin Fabric `SimpleViewManager` class, commands, and event dispatcher emitters
//! for `export_rn`.

use crate::naming::{escape_kotlin_string, kotlin_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridMethodSpec, HybridStructSpec, HybridType, HybridViewSpec,
};
use crate::targets::export_common::{
    event_handler_name, event_stem_pascal, event_wire_aliases, export_lib_stem,
};
use crate::writer::CodeWriter;

use super::super::rn_bridge::{
    emit_rn_dynamic_helpers, emit_rn_read_event_field, emit_rn_struct_codecs,
    emit_rn_write_prop_value, emit_rn_write_readable_array_elem, rn_prop_signature,
};

pub(super) fn emit_view_manager(
    out: &mut CodeWriter,
    file: &HybridFileSpec,
    view: &HybridViewSpec,
    structs: &[&HybridStructSpec],
    has_dynamic_value: bool,
    has_writable_helpers: bool,
) {
    let name = &view.name;
    let snake = export_lib_stem(file);
    let vtable_sym = view.vtable_symbol(file);
    writeln!(out, "@ReactModule(name = {name}ViewManager.REACT_CLASS)");
    writeln!(
        out,
        "class {name}ViewManager : SimpleViewManager<{name}HostView>() {{"
    );
    writeln!(out, "    companion object {{");
    writeln!(
        out,
        "        const val REACT_CLASS = \"{}\"",
        escape_kotlin_string(name)
    );
    writeln!(out, "        const val DEFAULT_LIBRARY = \"lib{snake}.so\"");
    writeln!(
        out,
        "        const val VTABLE_SYMBOL = \"{}\"",
        escape_kotlin_string(&vtable_sym)
    );
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    override fun getName(): String = REACT_CLASS");
    writeln!(out);
    writeln!(
        out,
        "    override fun createViewInstance(_reactContext: ThemedReactContext): {name}HostView {{"
    );
    writeln!(out, "        val _view = {name}HostView(_reactContext)");
    writeln!(
        out,
        "        val _libPath = _reactContext.applicationInfo.nativeLibraryDir + \"/\" + DEFAULT_LIBRARY"
    );
    writeln!(
        out,
        "        _view.surface.attachAppSymbol(_libPath, VTABLE_SYMBOL, false)"
    );
    if !view.events.is_empty() {
        writeln!(out, "        _view.surface.setOnEmittedEvent {{ _name, _payload ->");
        writeln!(
            out,
            "            dispatchEmittedEvent(_reactContext, _view, _name, _payload)"
        );
        writeln!(out, "        }}");
    }
    writeln!(out, "        return _view");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    override fun onAfterUpdateTransaction(_view: {name}HostView) {{"
    );
    writeln!(out, "        super.onAfterUpdateTransaction(_view)");
    writeln!(out, "        _view.flushProps()");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    override fun onDropViewInstance(_view: {name}HostView) {{"
    );
    writeln!(out, "        _view.destroy()");
    writeln!(out, "        super.onDropViewInstance(_view)");
    writeln!(out, "    }}");

    for prop in &view.props {
        let setter = format!("set{}", to_pascal_case(&prop.name));
        let param = kotlin_ident(&to_camel_case(&prop.name));
        let wire_key = escape_kotlin_string(&prop.name);
        let (kt_ty, annotation) = rn_prop_signature(file, prop);
        writeln!(out);
        writeln!(out, "    {annotation}");
        writeln!(
            out,
            "    fun {setter}(_view: {name}HostView, {param}: {kt_ty}) {{"
        );
        writeln!(out, "        val _w = _view.beginPropValue()");
        emit_rn_write_prop_value(out, "        ", "_w", &param, &prop.ty, 0);
        writeln!(out, "        _view.commitPropValue(\"{wire_key}\")");
        writeln!(out, "    }}");
    }

    writeln!(out);
    writeln!(out, "    @ReactProp(name = \"pairUrl\")");
    writeln!(out, "    fun setPairUrl(_view: {name}HostView, pairUrl: String?) {{");
    writeln!(out, "        _view.pairUrl = pairUrl");
    writeln!(out, "        _view.markPairDirty()");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    @ReactProp(name = \"pairToken\")");
    writeln!(out, "    fun setPairToken(_view: {name}HostView, pairToken: String?) {{");
    writeln!(out, "        _view.pairToken = pairToken");
    writeln!(out, "        _view.markPairDirty()");
    writeln!(out, "    }}");

    if !view.methods.is_empty() {
        emit_receive_command(out, name, &view.methods);
    }
    emit_event_constants(out, &view.events);
    if !view.events.is_empty() {
        emit_event_dispatchers(out, name, &view.events);
    }
    emit_rn_struct_codecs(out, structs);
    emit_rn_dynamic_helpers(out, has_dynamic_value, has_writable_helpers || has_dynamic_value);

    writeln!(out, "}}");
}

fn emit_receive_command(out: &mut CodeWriter, name: &str, methods: &[HybridMethodSpec]) {
    writeln!(out);
    writeln!(
        out,
        "    override fun receiveCommand(_root: {name}HostView, _commandId: String, _args: ReadableArray?) {{"
    );
    writeln!(out, "        when (_commandId) {{");
    for m in methods {
        let camel = to_camel_case(&m.name);
        let wire = escape_kotlin_string(&m.name);
        if camel == m.name {
            writeln!(out, "            \"{wire}\" -> {{");
        } else {
            writeln!(
                out,
                "            \"{}\", \"{wire}\" -> {{",
                escape_kotlin_string(&camel)
            );
        }
        if m.params.is_empty() {
            writeln!(out, "                val _w = BinWriter()");
            writeln!(out, "                val _mark = _w.beginMap(0)");
            writeln!(out, "                _w.end(_mark)");
            writeln!(
                out,
                "                _root.surface.dispatchCustomEvent(\"{wire}\", _w.toByteArray())"
            );
        } else {
            let mut req_checks = Vec::new();
            for (idx, p) in m.params.iter().enumerate() {
                if !matches!(p.ty, HybridType::Optional(_)) {
                    req_checks.push(format!("_args.size() <= {idx} || _args.isNull({idx})"));
                }
            }
            if !req_checks.is_empty() {
                writeln!(
                    out,
                    "                if (_args == null || {}) return",
                    req_checks.join(" || ")
                );
            }
            writeln!(out, "                val _w = BinWriter()");
            writeln!(out, "                val _mark = _w.beginMap({})", m.params.len());
            for (idx, p) in m.params.iter().enumerate() {
                let pkey = escape_kotlin_string(&p.name);
                let idx_s = idx.to_string();
                writeln!(out, "                _w.writeMapKey(\"{pkey}\")");
                if matches!(p.ty, HybridType::Optional(_)) {
                    writeln!(
                        out,
                        "                if (_args == null || _args.size() <= {idx} || _args.isNull({idx})) {{"
                    );
                    writeln!(out, "                    _w.writeNull()");
                    writeln!(out, "                }} else {{");
                    emit_rn_write_readable_array_elem(
                        out,
                        "                    ",
                        "_w",
                        "_args",
                        &idx_s,
                        &p.ty,
                        0,
                    );
                    writeln!(out, "                }}");
                } else {
                    emit_rn_write_readable_array_elem(
                        out,
                        "                ",
                        "_w",
                        "_args",
                        &idx_s,
                        &p.ty,
                        0,
                    );
                }
            }
            writeln!(out, "                _w.end(_mark)");
            writeln!(
                out,
                "                _root.surface.dispatchCustomEvent(\"{wire}\", _w.toByteArray())"
            );
        }
        writeln!(out, "            }}");
    }
    writeln!(out, "        }}");
    writeln!(out, "    }}");
}

fn emit_event_constants(out: &mut CodeWriter, events: &[HybridEventSpec]) {
    if events.is_empty() {
        return;
    }
    writeln!(out);
    writeln!(
        out,
        "    override fun getExportedCustomDirectEventTypeConstants(): MutableMap<String, Any> {{"
    );
    writeln!(out, "        return mutableMapOf(");
    for ev in events {
        let top = format!("top{}", event_stem_pascal(&ev.name));
        let handler = event_handler_name(&ev.name);
        writeln!(
            out,
            "            \"{}\" to mapOf(\"registrationName\" to \"{}\"),",
            escape_kotlin_string(&top),
            escape_kotlin_string(&handler)
        );
    }
    writeln!(out, "        )");
    writeln!(out, "    }}");
}

fn emit_event_dispatchers(out: &mut CodeWriter, name: &str, events: &[HybridEventSpec]) {
    writeln!(out);
    writeln!(
        out,
        "    fun dispatchEmittedEvent(_reactContext: ThemedReactContext, _view: {name}HostView, _eventName: String, _payloadBytes: ByteArray) {{"
    );
    writeln!(out, "        when (_eventName) {{");
    for ev in events {
        let emit_fn = format!("emit{}", event_stem_pascal(&ev.name));
        let aliases: Vec<String> = event_wire_aliases(&ev.name)
            .iter()
            .map(|a| format!("\"{}\"", escape_kotlin_string(a)))
            .collect();
        let call = if ev.params.is_empty() {
            format!("{emit_fn}(_reactContext, _view)")
        } else {
            format!("{emit_fn}(_reactContext, _view, _payloadBytes)")
        };
        writeln!(out, "            {} -> {call}", aliases.join(", "));
    }
    writeln!(out, "        }}");
    writeln!(out, "    }}");

    for ev in events {
        let emit_fn = format!("emit{}", event_stem_pascal(&ev.name));
        let top = format!("top{}", event_stem_pascal(&ev.name));
        writeln!(out);
        let sig = if ev.params.is_empty() {
            format!("fun {emit_fn}(_reactContext: ThemedReactContext, _view: {name}HostView)")
        } else {
            format!(
                "fun {emit_fn}(_reactContext: ThemedReactContext, _view: {name}HostView, _payloadBin: ByteArray)"
            )
        };
        writeln!(out, "    {sig} {{");
        writeln!(out, "        val _event: WritableMap = Arguments.createMap()");
        if !ev.params.is_empty() {
            writeln!(out, "        if (_payloadBin.isNotEmpty()) {{");
            writeln!(out, "            try {{");
            writeln!(out, "                val _r = BinReader(_payloadBin)");
            writeln!(out, "                if (_r.peekTag() != BinTag.MAP) return");
            writeln!(out, "                val _mark = _r.beginMap()");
            writeln!(out, "                for (_i in 0 until _mark.count) {{");
            writeln!(out, "                    when (_r.readMapKey()) {{");
            for p in &ev.params {
                let wire_key = escape_kotlin_string(&p.name);
                let js_key = escape_kotlin_string(&to_camel_case(&p.name));
                emit_rn_read_event_field(
                    out,
                    "                        ",
                    "_r",
                    "_event",
                    &wire_key,
                    &js_key,
                    &p.ty,
                );
            }
            writeln!(out, "                        else -> _r.skipValue()");
            writeln!(out, "                    }}");
            writeln!(out, "                }}");
            writeln!(out, "                _r.end(_mark)");
            writeln!(out, "                _r.expectEnd()");
            writeln!(out, "            }} catch (_: BinCodecException) {{");
            writeln!(out, "                return");
            writeln!(out, "            }}");
            writeln!(out, "        }}");
        }
        writeln!(
            out,
            "        val _dispatcher = UIManagerHelper.getEventDispatcher(_reactContext)"
        );
        writeln!(
            out,
            "        val _surfaceId = UIManagerHelper.getSurfaceId(_reactContext)"
        );
        writeln!(
            out,
            "        _dispatcher?.dispatchEvent({name}FabricEvent(_surfaceId, _view.id, \"{}\", _event))",
            escape_kotlin_string(&top)
        );
        writeln!(out, "    }}");
    }
}
