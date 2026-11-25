//! Dynamic slots of compiled templates. Every slot is one effect that writes exactly one op
//! (`SetText`, `SetRawProp`, `SetStyle`/`SetLayout`) when its output changes. A slot that reads
//! no signal runs once and is discarded.

use nve_abi::codec::Opcode;

use crate::frame::{LAYOUT_LEN, STYLE_LEN};
use crate::rt::with_rt;
use crate::signal::{create_effect, Memo, Signal};
use crate::view::{base_record, Template};

/// Values interpolated into text (`"Count: {count}"`): written without `core::fmt`.
pub trait TextPart {
    fn write_text(&self, out: &mut String);
}

impl TextPart for str {
    fn write_text(&self, out: &mut String) {
        out.push_str(self);
    }
}
impl TextPart for String {
    fn write_text(&self, out: &mut String) {
        out.push_str(self);
    }
}
impl TextPart for char {
    fn write_text(&self, out: &mut String) {
        out.push(*self);
    }
}
impl TextPart for bool {
    fn write_text(&self, out: &mut String) {
        out.push_str(if *self { "true" } else { "false" });
    }
}
impl<T: TextPart + ?Sized> TextPart for &T {
    fn write_text(&self, out: &mut String) {
        (**self).write_text(out);
    }
}
impl<T: TextPart + 'static> TextPart for Signal<T> {
    fn write_text(&self, out: &mut String) {
        self.with(|v| v.write_text(out));
    }
}
impl<T: TextPart + 'static> TextPart for Memo<T> {
    fn write_text(&self, out: &mut String) {
        self.with(|v| v.write_text(out));
    }
}

/// Decimal integer formatting (what `format!("{n}")` would pull `core::fmt` in for).
pub fn write_u64(mut n: u64, neg: bool, out: &mut String) {
    let mut tmp = [0u8; 20];
    let mut p = tmp.len();
    loop {
        p -= 1;
        tmp[p] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if neg {
        out.push('-');
    }
    // SAFETY: ASCII digits only.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&tmp[p..]) });
}

macro_rules! uint_text {
    ($($t:ty),*) => {$(impl TextPart for $t {
        fn write_text(&self, out: &mut String) { write_u64(*self as u64, false, out) }
    })*};
}
macro_rules! sint_text {
    ($($t:ty),*) => {$(impl TextPart for $t {
        fn write_text(&self, out: &mut String) { write_u64((*self as i64).unsigned_abs(), *self < 0, out) }
    })*};
}
uint_text!(u8, u16, u32, u64, usize);
sint_text!(i8, i16, i32, i64, isize);

// Monomorphization discipline: every generic entry point only boxes its closure and calls a
// non-generic core, so a slot costs one closure body + one vtable, not a copy of the runtime.

/// `key == ""`: `SetText`; otherwise `SetRawProp(key, string)`.
fn string_slot(node: u32, key: &'static str, mut f: Box<dyn FnMut(&mut String)>) {
    let mut last: Option<String> = None;
    let mut buf = String::new();
    create_effect(
        Box::new(move || {
            buf.clear();
            f(&mut buf);
            if last.as_deref() != Some(buf.as_str()) {
                with_rt(|rt| if key.is_empty() { rt.frame().text(node, &buf) } else { rt.frame().raw_str(node, key, &buf) });
                last = Some(std::mem::take(&mut buf));
            }
        }),
        false,
    );
}

/// Dynamic text of node `node`.
#[doc(hidden)]
pub fn text(node: u32, f: impl FnMut(&mut String) + 'static) {
    string_slot(node, "", Box::new(f));
}

/// Dynamic string raw prop (`value: "{query}"`, `test_id: "row-{i}"`).
#[doc(hidden)]
pub fn raw(node: u32, key: &'static str, f: impl FnMut(&mut String) + 'static) {
    string_slot(node, key, Box::new(f));
}

/// Packed `0xRRGGBBAA` color (CommandBuffer byte order r, g, b, a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const fn hex(rgb: u32) -> Self {
        Color((rgb << 8) | 0xff)
    }
    fn bytes(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }
}

/// Color values accepted by dynamic `color`/`background-color`/`border-color` declarations.
pub trait IntoColor {
    fn into_color(self) -> Color;
}
impl IntoColor for Color {
    fn into_color(self) -> Color {
        self
    }
}
impl IntoColor for &str {
    /// `#rrggbb` / `#rrggbbaa` (runtime hex only; static colors are parsed at compile time).
    fn into_color(self) -> Color {
        let h = self.as_bytes();
        let nib = |c: u8| match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => 0,
        } as u32;
        let mut v = 0u32;
        for &c in h.iter().skip(1) {
            v = (v << 4) | nib(c);
        }
        match h.len() {
            7 => Color::hex(v),
            9 => Color(v),
            _ => Color(0),
        }
    }
}
impl IntoColor for &String {
    fn into_color(self) -> Color {
        self.as_str().into_color()
    }
}

/// Numeric values accepted by dynamic dimension/number declarations (`{w}px`, `{p}%`).
pub trait IntoF32 {
    fn into_f32(self) -> f32;
}
macro_rules! num_f32 {
    ($($t:ty),*) => {$(impl IntoF32 for $t { #[inline] fn into_f32(self) -> f32 { self as f32 } })*};
}
num_f32!(f32, f64, u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);

/// Reactive values in style declarations are read (and tracked) by the slot.
macro_rules! reactive_style_value {
    ($($h:ident),*) => {$(
        impl<T: IntoF32 + Clone + 'static> IntoF32 for $h<T> {
            fn into_f32(self) -> f32 { self.get().into_f32() }
        }
        impl<T: IntoColor + Clone + 'static> IntoColor for $h<T> {
            fn into_color(self) -> Color { self.get().into_color() }
        }
    )*};
}
reactive_style_value!(Signal, Memo);

/// Mutable copy of a node's encoded `StyleProps`/`LayoutProps` payloads; the compiler emits
/// field writes at fixed byte offsets (the CommandBuffer layout, pinned by compiler tests).
pub struct StylePatch {
    style: [u8; STYLE_LEN],
    layout: [u8; LAYOUT_LEN],
}

impl StylePatch {
    pub fn color(&mut self, off: usize, v: impl IntoColor) {
        self.style[off..off + 4].copy_from_slice(&v.into_color().bytes());
    }
    pub fn style_f32(&mut self, off: usize, v: impl IntoF32) {
        self.style[off..off + 4].copy_from_slice(&v.into_f32().to_le_bytes());
    }
    pub fn layout_f32(&mut self, off: usize, v: impl IntoF32) {
        self.layout[off..off + 4].copy_from_slice(&v.into_f32().to_le_bytes());
    }
    /// `Dimension`: tag 1 = points, 2 = percent.
    pub fn dim(&mut self, off: usize, tag: u8, v: impl IntoF32) {
        self.layout[off] = tag;
        self.layout[off + 1..off + 5].copy_from_slice(&v.into_f32().to_le_bytes());
    }
}

/// Dynamic style/layout of node `node`. `layout_rec`/`style_rec` index the template's base
/// payload records (`u8::MAX` = that half is static and not managed by this slot).
#[doc(hidden)]
pub fn style(node: u32, t: &'static Template, layout_rec: u8, style_rec: u8, f: impl FnMut(&mut StylePatch) + 'static) {
    style_slot(node, t, layout_rec, style_rec, Box::new(f));
}

type PatchFn = Box<dyn FnMut(&mut StylePatch)>;

fn style_slot(node: u32, t: &'static Template, layout_rec: u8, style_rec: u8, mut f: PatchFn) {
    let mut last: Option<StylePatch> = None;
    create_effect(
        Box::new(move || {
            let mut p = StylePatch { style: [0; STYLE_LEN], layout: [0; LAYOUT_LEN] };
            if layout_rec != u8::MAX {
                base_record(t, layout_rec, &mut p.layout);
            }
            if style_rec != u8::MAX {
                base_record(t, style_rec, &mut p.style);
            }
            f(&mut p);
            let (lay, sty) = match &last {
                Some(l) => (l.layout != p.layout, l.style != p.style),
                None => (true, true),
            };
            with_rt(|rt| {
                let fr = rt.frame();
                if layout_rec != u8::MAX && lay {
                    fr.payload(Opcode::SetLayout, node, &p.layout);
                }
                if style_rec != u8::MAX && sty {
                    fr.payload(Opcode::SetStyle, node, &p.style);
                }
            });
            last = Some(p);
        }),
        // Dev builds keep static style slots alive so a Tier-1 patch of the base can re-run them.
        cfg!(feature = "dev"),
    );
}
