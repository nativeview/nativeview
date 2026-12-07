{%- if let Some(doc) = e.doc %}

/// {{ spell::one_line(doc) }}
{%- else %}

{%- endif %}
enum {{ e.name }} {
{%- for v in e.variants %}
  {{ dart::variant(v.name) }}({{ spell::int(v.value) }}){% if loop.last %};{% else %},{% endif %}
{%- endfor %}

  const {{ e.name }}(this.code);
  final int code;

  static {{ e.name }}{% if e.dart_fallback.is_none() %}?{% endif %} fromCode(int code) {
    return switch (code) {
{%- for v in e.variants %}
{%- if !model::is_dart_fallback(e, v) %}
      {{ spell::int(v.value) }} => {{ e.name }}.{{ dart::variant(v.name) }},
{%- endif %}
{%- endfor %}
{%- if let Some(fallback) = e.dart_fallback %}
      _ => {{ e.name }}.{{ dart::variant(fallback) }},
{%- else %}
      _ => null,
{%- endif %}
    };
  }
}
