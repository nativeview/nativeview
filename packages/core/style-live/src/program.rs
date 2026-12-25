//! The code of a style as data.

use nativeview_codec::NvCodec;

/// An expression that sets a style, such as `style.padding(8.0)`.
///
/// It has the parts of Rust that the class translation produces, and the literals and builder calls
/// that people write. Names stand for the items of `nativeview-style` they had in the source, by
/// their last two parts (`Overflow::Hidden`).
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub enum Expr {
    /// `true`
    Bool(bool),
    /// `10`, of any integer type.
    Int(i64),
    /// `0.5`
    Float(f32),
    /// `"Inter"`
    Str(String),
    /// A variable.
    Var(String),
    /// A constant, or a variant without fields: `Overflow::Hidden`.
    Const(String),
    /// A function, or a variant with fields: `Dimension::Points(4.0)`.
    Call(String, Vec<Expr>),
    /// Calls on a value, one after another: `style.padding(8.0).gap(4.0)`. A long style is one flat
    /// list and not a deep tree.
    Chain(Box<Expr>, Vec<Step>),
    /// `EdgeInsets { top: 4.0, .. }`
    Record(String, Vec<Field>),
    /// `[a, b]`
    List(Vec<Expr>),
    /// `if a { b } else { c }`
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `{ a; b }`. The value is that of the last one. What it declares ends with it.
    Block(Vec<Expr>),
    /// `let name = value;`
    Let(String, Box<Expr>),
    /// `name = value;`
    Set(String, Box<Expr>),
}

/// One call of an [`Expr::Chain`].
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub struct Step {
    /// Name of the method. A field is a method without arguments.
    pub name: String,
    /// Its arguments.
    pub args: Vec<Expr>,
}

/// One field of an [`Expr::Record`].
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub struct Field {
    /// Name of the field.
    pub name: String,
    /// Its value.
    pub value: Expr,
}

/// What stands at a place of the source now, where the app was built with something else.
/// `nv` sends the app all of them (`HotPatchMsg::SourceEdits`).
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub struct Edit {
    /// File, as `core::panic::Location` names it.
    pub file: String,
    /// Line in the source the app was built from.
    pub line: u32,
    /// Column in that line.
    pub column: u32,
    /// The new code.
    pub code: Code,
}

/// What can stand at a place.
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub enum Code {
    /// A class string or a call on a style. The program sets [`STYLE`].
    Style(Expr),
    /// The value of an input of an element.
    Value(Expr),
    /// A text with expressions in it: `"{count} items"`.
    Text(Vec<Part>),
}

/// A part of a text.
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub enum Part {
    /// Characters.
    Str(String),
    /// The expression with this number, counted from 0 in the source the app was built from. Only
    /// the compiler can carry it out, so it has to be one that the app has.
    Hole(u32),
}

/// The variable that holds the style. A program for a place in the source starts with the style as
/// the writes before it left it, and ends with what is in this variable.
pub const STYLE: &str = "__nv_style";
/// The variable that holds the theme.
pub const THEME: &str = "__nv_theme";
/// The variable that holds platform, direction and insets.
pub const ENV: &str = "__nv_env";
