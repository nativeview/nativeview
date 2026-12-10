{#- `nv_get_interface` vtables (`#[nativeview_abi(interface = ..)]`) as `dart:ffi` structs, each slot
    typed `Nv<Module><Method>Native` so equally named slots of two interfaces never collide. -#}
{%- macro interfaces(ifaces, aliases, local_aliases, callbacks) %}
{%- for iface in ifaces %}
{%- for method in iface.methods %}

typedef Nv{{ spell::pascal(model::module_name(iface)) }}{{ spell::pascal(method.name) }}Native = {{ dart::fn_sig(aliases, local_aliases, callbacks, method.params, method.return_type, false) }};
{%- endfor %}
{%- if let Some(doc) = iface.doc %}

/// {{ spell::one_line(doc) }}
{%- else %}

{%- endif %}
final class {{ iface.name }} extends ffi.Struct {
{%- for method in iface.methods %}
  external ffi.Pointer<ffi.NativeFunction<Nv{{ spell::pascal(model::module_name(iface)) }}{{ spell::pascal(method.name) }}Native>> {{ spell::camel(method.name) }};
{%- endfor %}
}
{%- endfor %}
{%- endmacro -%}
