//! Owned `<Table>Value` emission for `#[derive(NvTable)]`.
//!
//! One detached, value-compared snapshot per table (sibling of the generated `<Table>Ref` /
//! `<Table>Mut`), so declarative builders (`nativeview_view::table_effect`) never hand-mirror a
//! table schema:
//!
//! | schema field | value field | written through |
//! | :--- | :--- | :--- |
//! | scalar `T` (incl. `Option<T>`, `WordEnum`, `word_flags!`) | `T` | `.field(v)` |
//! | `Str` | `String` | `.field(&v)` |
//! | `Res<R>` | `Option<R>` (`None` releases) | `.field(v.as_ref())` |
//! | any field of an `#[nv_table(inherited)]` table | `Option<mapped>` (`None` inherits) | `.field(..)` / `.clear_field()` |
//!
//! `Default` decodes every scalar from `DESC.defaults` (the same words `default_words` /
//! `clear_*` read), so it can never drift from `#[default(..)]`. `PartialEq` compares `f32` /
//! `f64` (also inside `Option`) bitwise, so a `NaN` prop still short-circuits reactive diffing,
//! which makes `Eq` sound. `Clone` / `Debug` / `PartialEq` / `Eq` are emitted behind
//! `for<'__nv> Inner: Trait` bounds on each field's innermost type (the higher-ranked form defers
//! the check to use sites), so every table gets a value type with no opt-out: one holding a
//! non-`Eq` resource (e.g. `f32` geometry) still gets `PartialEq`, a test blob without `Debug`
//! still gets `write`. The value is `Copy` iff the table has no `Str` / `Res` field. Event
//! listener bitsets and the inherited explicit mask are row-internal and never part of the value.

use super::{Class, Field, Table, S};

/// Float kind of a scalar field (`f32` / `f64` or `Option` of either), compared bitwise.
fn float_kind(f: &Field) -> Option<&'static str> {
    let short = match (&f.class, f.inner_opt_short.as_deref()) {
        (Class::Scalar, Some(inner)) => inner,
        (Class::Scalar, None) if !f.ty.contains('<') => f.short_ty.as_str(),
        _ => return None,
    };
    match short {
        "f32" => Some("f32"),
        "f64" => Some("f64"),
        _ => None,
    }
}

/// Value type of `f` before the inherited `Option` wrap.
fn base_ty(f: &Field) -> String {
    match &f.class {
        Class::Scalar => f.ty.clone(),
        Class::Str => "::std::string::String".into(),
        Class::Res(r) => format!("::core::option::Option<{r}>"),
    }
}

/// Bitwise-aware equality of `a` vs `b` for one field.
fn eq_expr(t: &Table, f: &Field) -> String {
    let n = &f.name;
    let Some(fk) = float_kind(f) else {
        return format!("self.{n} == other.{n}");
    };
    let bits = match (t.inherited, f.inner_opt_short.is_some()) {
        (false, false) => return format!("{fk}::to_bits(self.{n}) == {fk}::to_bits(other.{n})"),
        (false, true) | (true, false) => format!("{fk}::to_bits"),
        (true, true) => format!("|__v: ::core::option::Option<{fk}>| __v.map({fk}::to_bits)"),
    };
    format!("self.{n}.map({bits}) == other.{n}.map({bits})")
}

/// Builder call writing `__v` (a reference to the base value) into setter `n`.
fn set_call(f: &Field, v: &str) -> String {
    let n = &f.name;
    match &f.class {
        Class::Scalar => format!("{n}(*{v})"),
        Class::Str => format!("{n}({v})"),
        Class::Res(_) => format!("{n}({v}.as_ref())"),
    }
}

/// Default expression of `f` (non-inherited): scalars decode the table's default words.
fn default_expr(id: &str, idx: usize, f: &Field) -> String {
    match &f.class {
        Class::Scalar => format!(
            "{{ \
                const __F: {S}::FieldDesc = <{id} as {S}::NvTable>::DESC.fields[{idx}]; \
                const __MASK: u32 = if __F.bits >= 32 {{ u32::MAX }} else {{ ((1u32 << __F.bits) - 1) << __F.shift }}; \
                <{ty} as {S}::ScalarField>::read_row(<{id} as {S}::NvTable>::DESC.defaults, __F.word as usize, __F.shift as u32, __MASK, __F.val_word as usize) \
            }}",
            ty = f.ty
        ),
        Class::Str => "::std::string::String::new()".into(),
        Class::Res(_) => "::core::option::Option::None".into(),
    }
}

pub(super) fn emit_value(t: &Table) -> String {
    let id = &t.ident;
    let vis = &t.vis;
    let copy = t.fields.iter().all(|f| matches!(f.class, Class::Scalar));
    let derives = if copy { "#[derive(Clone, Copy)]" } else { "" };
    let (mut fields, mut defaults, mut eqs, mut eq_bounds, mut writes) =
        (String::new(), String::new(), Vec::new(), String::new(), String::new());
    let (mut bounded, mut clones, mut debugs) = (Vec::<String>::new(), String::new(), String::new());
    for (idx, f) in t.fields.iter().enumerate() {
        let n = &f.name;
        let base = base_ty(f);
        let ty = if t.inherited { format!("::core::option::Option<{base}>") } else { base.clone() };
        let doc: String = if f.doc.is_empty() {
            format!("#[doc = {}]", crate::emit::quote_str(&format!("Table field `{n}`.")))
        } else {
            f.doc.iter().map(|d| format!("#[doc = {}]", crate::emit::quote_str(d))).collect()
        };
        fields.push_str(&format!("{doc} pub {n}: {ty},"));
        let def = if t.inherited { "::core::option::Option::None".into() } else { default_expr(id, idx, f) };
        defaults.push_str(&format!("{n}: {def},"));
        eqs.push(eq_expr(t, f));
        // Bound the innermost type: a deferred `for<'__nv> Option<X>: Eq` still fails eagerly.
        let inner = match &f.class {
            Class::Res(r) => Some(r.as_str()),
            Class::Scalar => Some(f.inner_opt_full.as_deref().unwrap_or(f.ty.as_str())),
            Class::Str => None,
        };
        if let Some(inner) = inner {
            bounded.push(inner.to_owned());
            if float_kind(f).is_none() {
                eq_bounds.push_str(&format!("for<'__nv> {inner}: ::core::cmp::Eq,"));
            }
        }
        clones.push_str(&format!("{n}: ::core::clone::Clone::clone(&self.{n}),"));
        debugs.push_str(&format!(".field({}, &self.{n})", crate::emit::quote_str(n)));
        let set = set_call(f, "__v");
        writes.push_str(&if t.inherited {
            format!(
                "let __e = match &self.{n} {{ ::core::option::Option::Some(__v) => __e.{set}, ::core::option::Option::None => __e.clear_{n}() }};"
            )
        } else {
            format!("let __e = {{ let __v = &self.{n}; __e.{set} }};")
        });
    }
    let eq_body = if eqs.is_empty() { "let _ = other; true".to_owned() } else { eqs.join(" && ") };
    let where_of = |bounds: String| if bounds.is_empty() { bounds } else { format!("where {bounds}") };
    let bound_all = |tr: &str| -> String {
        where_of(bounded.iter().map(|b| format!("for<'__nv> {b}: {tr},")).collect())
    };
    let eq_where = where_of(eq_bounds);
    let pe_where = bound_all("::core::cmp::PartialEq");
    let dbg_where = bound_all("::core::fmt::Debug");
    let clone_impl = if copy {
        String::new()
    } else {
        format!(
            "impl ::core::clone::Clone for {id}Value {cl_where} {{ \
                #[inline] fn clone(&self) -> Self {{ Self {{ {clones} }} }} \
            }}",
            cl_where = bound_all("::core::clone::Clone")
        )
    };
    let id_str = crate::emit::quote_str(&format!("{id}Value"));
    let mode = if t.inherited { "`None` fields inherit from the parent (`clear_*`)" } else { "every field is written" };
    format!(
        r#"
/// Owned, value-compared snapshot of one [`{id}`] row (generated by `#[derive(NvTable)]`).
///
/// Pass it to a value-keyed writer (`nativeview_view::table_value(value)`): equal
/// values skip the write, so unchanged strings and resources are never re-interned.
///
/// `Clone` / `Debug` / `PartialEq` / `Eq` hold whenever every field type provides them.
{derives}
{vis} struct {id}Value {{ {fields} }}

{clone_impl}

impl ::core::fmt::Debug for {id}Value {dbg_where} {{
    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {{
        f.debug_struct({id_str}){debugs}.finish()
    }}
}}

impl ::core::default::Default for {id}Value {{
    #[inline]
    fn default() -> Self {{ Self {{ {defaults} }} }}
}}

impl ::core::cmp::PartialEq for {id}Value {pe_where} {{
    #[inline]
    fn eq(&self, other: &Self) -> bool {{ {eq_body} }}
}}

impl ::core::cmp::Eq for {id}Value {eq_where} {{}}

impl {id}Value {{
    /// Writes this value onto `node`'s [`{id}`] row inside `tx` ({mode}).
    #[inline]
    pub fn write(&self, tx: &mut {S}::Transaction<'_>, node: {S}::NodeId) {{
        let __e = tx.edit::<{id}>(node);
        {writes}
        let _ = __e;
    }}
}}

impl {S}::TableValue for {id}Value {{
    type Table = {id};

    #[inline]
    fn write(&self, tx: &mut {S}::Transaction<'_>, node: {S}::NodeId) {{
        {id}Value::write(self, tx, node);
    }}
}}
"#
    )
}
