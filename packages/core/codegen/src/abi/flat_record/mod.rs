//! Validating readers for flat records (`nativeview_codec::FlatRecordDesc`).
//!
//! One template per host language renders a descriptor into a view of the record: typed fields, items
//! read by index, strict validation. The view borrows the record's bytes; only Java's, which its hosts
//! keep across frames, owns its values. The rules ([`nativeview_codec::FlatRecordDesc`])
//! are the ones the Rust reader runs, and [`vectors`] proves it: the shared vectors carry the Rust
//! verdict and values, and every host suite reads them.

mod model;
mod probes;
mod validate;
pub mod vectors;

use askama::Template;
use nativeview_codec::FlatRecordDesc;

use model::{
    CXX as CXX_LANG, DART as DART_LANG, Field, JAVA as JAVA_LANG, Lang, Record,
    SWIFT as SWIFT_LANG, TS as TS_LANG,
};

use super::{CXX, DART, JAVA, SWIFT, TS, render};
use crate::abi::flat_op::ScalarKind;
use crate::abi::spell;
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

macro_rules! record_templates {
    ($($name:ident: $path:literal, $lang:ident;)*) => {$(
        #[derive(Template)]
        #[template(path = $path, escape = "none")]
        struct $name<'a> {
            r: &'a Record,
        }

        #[allow(dead_code, reason = "each language uses the spellings its syntax needs")]
        impl $name<'_> {
            const LANG: Lang = $lang;

            fn bad(&self, f: &Field, var: &str) -> String {
                f.bad(&Self::LANG, var)
            }

            fn bad_out(&self, f: &Field) -> String {
                f.bad(&Self::LANG, &format!("out.{}", f.name))
            }

            fn bad_word(&self, f: &Field) -> String {
                f.bad(&Self::LANG, &format!("{}Word", f.camel))
            }

            fn clamp(&self, f: &Field, var: &str) -> String {
                f.clamp(&Self::LANG, var)
            }

            fn clamp_out(&self, f: &Field) -> String {
                f.clamp(&Self::LANG, &format!("out.{}", f.name))
            }

            /// The Swift value of loaded word or float `var`.
            fn swift_value(&self, f: &Field, var: &str) -> String {
                match f.kind {
                    _ if f.flag => format!("{var} != 0"),
                    ScalarKind::ColorRgba => format!("Rgba(packed: {var})"),
                    _ => f.clamp(&Self::LANG, var),
                }
            }

            fn camel(&self, name: &str) -> String {
                spell::camel(name)
            }

            fn screaming(&self, name: &str) -> String {
                spell::screaming(name)
            }

            /// Whether the view leaves `f` out: it only positions the list, or only Rust reads it.
            fn is_local(&self, f: &Field) -> bool {
                f.rust_only || self.r.list.as_ref().is_some_and(|l| l.offset == Some(f.name))
            }

            /// Every member the constructor sets: `(type, name)`.
            fn members(&self) -> Vec<(&'static str, String)> {
                let r = self.r;
                let mut out = Vec::new();
                if let Some(h) = &r.header {
                    out.push(("int", "tag".to_owned()));
                    out.extend(h.fields.iter().map(|f| ("int", f.camel.clone())));
                }
                out.extend(r.fields.iter().map(|f| (f.java_type(), f.camel.clone())));
                out.extend(r.string.iter().map(|s| ("String", s.camel.clone())));
                out
            }
        }
    )*};
}

record_templates! {
    CxxRecord: "c/flat_record.hpp", CXX_LANG;
    JavaRecord: "java/FlatRecord.java", JAVA_LANG;
    DartRecord: "dart/flat_record.dart", DART_LANG;
    SwiftRecord: "swift/FlatRecord.swift", SWIFT_LANG;
    TsRecord: "ts/flat_record.ts", TS_LANG;
}

impl JavaRecord<'_> {
    /// [`Self::members`] plus any list words and word-slice backing arrays.
    fn stored(&self) -> Vec<(&'static str, String)> {
        let mut out = self.members();
        out.extend(self.r.list.iter().map(|_| ("int[]", "items".to_owned())));
        if self.r.slices.is_some() {
            out.push(("int[]", "sliceEnds".to_owned()));
            out.push(("byte[]", "sliceBytes".to_owned()));
        }
        out
    }

    fn params(&self) -> String {
        let out: Vec<String> = self
            .stored()
            .iter()
            .map(|(ty, name)| format!("{ty} {name}"))
            .collect();
        out.join(", ")
    }

    fn args(&self) -> String {
        let out: Vec<String> = self.stored().into_iter().map(|(_, name)| name).collect();
        out.join(", ")
    }

    /// Statements that read `f` (`byte` / `word`: plus this offset) of the item at byte `p`, check it
    /// as `var` and store the value to report in `out`, where the item starts at `o`.
    fn item_word(&self, f: &Field, byte: &str, word: &str, var: &str) -> Vec<String> {
        let sum = |parts: [&str; 3]| {
            parts
                .into_iter()
                .filter(|p| !p.is_empty() && *p != "0")
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let from = sum(["p", &f.at.to_string(), byte]);
        let to = sum(["o", &(f.at / 4).to_string(), word]);
        let (ty, get) = if f.is_float() {
            ("float", "getFloat")
        } else {
            ("int", "getInt")
        };
        let mut out = vec![format!("final {ty} {var} = buf.{get}({from});")];
        if f.is_checked() {
            out.push(format!("if ({}) return null;", f.bad(&Self::LANG, var)));
        }
        let value = f.clamp(&Self::LANG, var);
        let value = if f.is_float() {
            format!("Float.floatToRawIntBits({value})")
        } else {
            value
        };
        out.push(format!("out[{to}] = {value};"));
        out
    }

    /// Whether [`Self::stored`] member `name` of type `ty` equals `o`'s; floats compare by bits.
    fn same(&self, ty: &str, name: &str) -> String {
        match ty {
            "float" => {
                format!("Float.floatToRawIntBits({name}) == Float.floatToRawIntBits(o.{name})")
            }
            "int[]" | "byte[]" => format!("Arrays.equals({name}, o.{name})"),
            "String" => format!("Objects.equals({name}, o.{name})"),
            _ => format!("{name} == o.{name}"),
        }
    }

    fn hash(&self, ty: &str, name: &str) -> String {
        match ty {
            "float" => format!("Float.floatToRawIntBits({name})"),
            "int[]" | "byte[]" => format!("Arrays.hashCode({name})"),
            "String" => format!("Objects.hashCode({name})"),
            "boolean" => format!("({name} ? 1 : 0)"),
            _ => name.to_owned(),
        }
    }
}

impl DartRecord<'_> {
    fn needs_data(&self) -> bool {
        self.r.list.is_some() || self.r.slices.is_some()
    }

    fn params(&self) -> String {
        let mut out: Vec<String> = self
            .members()
            .iter()
            .map(|(_, name)| format!("this.{name}"))
            .collect();
        if self.needs_data() {
            out.push("this._data".to_owned());
        }
        if self.r.list.is_some() {
            out.push("this._items".to_owned());
        }
        if self.r.slices.is_some() {
            out.push("this._bytes".to_owned());
            out.push("this._slicesTable".to_owned());
        }
        out.join(", ")
    }

    fn args(&self) -> String {
        let mut out: Vec<String> = self.members().into_iter().map(|(_, name)| name).collect();
        if self.needs_data() {
            out.push("data".to_owned());
        }
        if self.r.list.is_some() {
            out.push("items".to_owned());
        }
        if self.r.slices.is_some() {
            out.push("bytes".to_owned());
            out.push("slicesTable".to_owned());
        }
        out.join(", ")
    }
}

impl TsRecord<'_> {
    fn needs_view(&self) -> bool {
        self.r.list.is_some() || self.r.slices.is_some()
    }

    /// The public members the constructor sets: `(type, name)`.
    fn ts_members(&self) -> Vec<(&'static str, &str)> {
        let r = self.r;
        let mut out = Vec::new();
        if let Some(h) = &r.header {
            out.push(("number", "tag"));
            out.extend(h.fields.iter().map(|f| ("number", f.camel.as_str())));
        }
        out.extend(r.fields.iter().map(|f| (f.ts_type(), f.camel.as_str())));
        out.extend(r.string.iter().map(|s| ("string | null", s.camel.as_str())));
        out
    }

    fn ts_params(&self) -> String {
        let mut out: Vec<String> = self
            .ts_members()
            .iter()
            .map(|(ty, name)| format!("{name}: {ty}"))
            .collect();
        if self.needs_view() {
            out.push("view: DataView".to_owned());
        }
        if self.r.list.is_some() {
            out.push("items: number".to_owned());
        }
        if self.r.slices.is_some() {
            out.push("raw: Uint8Array".to_owned());
            out.push("slicesTable: number".to_owned());
        }
        out.join(", ")
    }

    fn ts_args(&self) -> String {
        let mut out: Vec<&str> = self
            .ts_members()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        if self.needs_view() {
            out.push("view");
        }
        if self.r.list.is_some() {
            out.push("items");
        }
        if self.r.slices.is_some() {
            out.push("bytes");
            out.push("slicesTable");
        }
        out.join(", ")
    }
}

/// The C++, Java, Dart, Swift and TypeScript readers of core `records`, next to the static host
/// runtimes.
pub fn generate_flat_record_files(
    records: &[&'static FlatRecordDesc],
) -> Result<Vec<GeneratedFile>, CodegenError> {
    let mut files = Vec::with_capacity(records.len() * 5);
    for desc in records {
        let r = &Record::new(desc)?;
        let (name, snake) = (r.name, r.snake.as_str());
        files.push(render(
            &CxxRecord { r },
            format!("{CXX}/include/nv/generated/nv_{snake}.generated.hpp"),
        )?);
        files.push(render(
            &JavaRecord { r },
            format!("{JAVA}/main/java/io/github/nativeview/host/generated/Nv{name}View.java"),
        )?);
        files.push(render(
            &DartRecord { r },
            format!("{DART}/lib/src/generated/nv_{snake}.generated.dart"),
        )?);
        files.push(render(
            &SwiftRecord { r },
            format!("{SWIFT}/Sources/NativeViewHost/Nv{name}View.generated.swift"),
        )?);
        files.push(render(
            &TsRecord { r },
            format!("{TS}/src/generated/nv_{snake}.generated.ts"),
        )?);
    }
    Ok(files)
}
