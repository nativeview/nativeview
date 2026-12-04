{#- Record and enum emission shared by every C ABI header template. -#}
{%- macro enum_def(e) %}
{%- if let Some(doc) = e.doc %}
/* {{ spell::one_line(doc) }} */
{%- endif %}
#ifndef NV_ENUM_{{ spell::screaming(e.name) }}_DEFINED
#define NV_ENUM_{{ spell::screaming(e.name) }}_DEFINED
typedef enum {{ e.name }} {
{%- for v in e.variants %}
  {{ model::c_enum_prefix(e) }}{{ spell::screaming(v.name) }} = {{ spell::int(v.value) }},
{%- endfor %}
} {{ e.name }};
#endif
{% endmacro -%}

{%- macro typedefs(records) %}
/* Every record is declared up front so records can point at each other in any order. */
{%- for r in records %}
typedef {% if r.is_union %}union{% else %}struct{% endif %} {{ r.name }} {{ r.name }};
{%- endfor %}
{%- endmacro -%}

{%- macro definitions(records, aliases) %}
{%- for r in records %}
{%- if let Some(doc) = r.doc %}
/* {{ spell::one_line(doc) }} */
{%- endif %}
{%- if let Some(n) = r.slab_align %}
/* Rust aligns `{{ r.name }}` slabs to {{ n }} bytes (`align({{ n }})`); that changes no size or layout here, so C
 * keeps the natural alignment Swift's ClangImporter imports as a plain value type. A C producer that
 * hands Rust a `{{ r.name }}` array must still allocate it {{ n }}-byte aligned (`aligned_alloc({{ n }}, ...)`). */
{%- endif %}
{% if r.is_union %}union{% else %}struct{% endif %} {{ r.name }} {
{%- for f in r.fields %}
  {% if loop.first %}{% if let Some(n) = r.alignas %}NV_ALIGNAS({{ n }}) {% endif %}{% endif %}{{ c::field_decl(aliases, f) }};
{%- endfor %}
};
{% endfor %}
{%- endmacro -%}

{#- Layout locks; `NvDetailU64AlignProbe` (declared by `nv_abi.generated.h`) tells i386 System V apart. -#}
{%- macro asserts(records) %}
#define NV_ABI_U64_FIELD_ALIGN offsetof(NvDetailU64AlignProbe, value)
{%- for r in records %}
NV_STATIC_ASSERT(sizeof({{ r.name }}) == {{ c::width(r.size) }}, "{{ r.name }} size");
NV_STATIC_ASSERT(NV_ALIGNOF({{ r.name }}) == {{ c::width(r.align) }}, "{{ r.name }} alignment");
{%- for f in r.fields %}
NV_STATIC_ASSERT(offsetof({{ r.name }}, {{ f.name() }}) == {{ c::width(f.offset) }}, "{{ r.name }}.{{ f.name() }} offset");
{%- endfor %}
{%- endfor %}
#undef NV_ABI_U64_FIELD_ALIGN
{%- endmacro -%}
