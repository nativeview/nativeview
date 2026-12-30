//! Serializable monomorphized function and static IR, independent of `TyCtxt`.
//!
//! Each `IrFn` / `IrStatic` captures everything the link-time hybrid lowerer needs to emit
//! either Object-model JS or linear-memory (`ArrayBuffer`) JS once the whole-program
//! [`crate::classify::ByteSet`] is known.

use serde::{Deserialize, Serialize};

use crate::ir::TypeId;
use crate::item::JsName;
use crate::jsast::Loc;

/// The link-time IR payload attached to a [`crate::item::LinkItem`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrItem {
    Fn(IrFn),
    Static(IrStatic),
    /// Statics that point at each other, in the order they have in their ring ([`crate::ring`]).
    Ring(Vec<(JsName, IrStatic)>),
}

/// A monomorphized function body.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IrFn {
    pub(crate) locals: Vec<IrLocal>,
    pub(crate) arg_count: usize,
    pub(crate) tracks_caller: bool,
    pub(crate) blocks: Vec<IrBlock>,
}

/// A monomorphized static item.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IrStatic {
    pub(crate) ty: TypeId,
    pub(crate) init: IrConst,
}

/// One MIR local inside an [`IrFn`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IrLocal {
    pub(crate) name: String,
    pub(crate) ty: TypeId,
    pub(crate) is_param: bool,
    /// Arity of a `"rust-call"` spread tuple parameter, if this local is one.
    pub(crate) spread_arity: Option<usize>,
    /// Whether a reference/raw-pointer/drop-glue directly targets this local.
    pub(crate) bare_borrowed: bool,
    /// Whether an assignment to this local overwrites its object ([`crate::body::uses::Uses::keeps_object`]).
    pub(crate) keeps_object: bool,
}

/// One non-cleanup basic block.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IrBlock {
    pub(crate) stmts: Vec<IrStmt>,
    pub(crate) term: IrTerm,
}

/// A statement inside an [`IrBlock`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrStmt {
    Assign {
        place: IrPlace,
        rvalue: IrRvalue,
    },
    SetDiscriminant {
        place: IrPlace,
        ty: TypeId,
        variant: u32,
    },
    CopyNonOverlapping {
        src: IrOperand,
        dst: IrOperand,
        count: IrOperand,
        pointee: TypeId,
    },
    Loc(Loc),
}

/// A MIR place (local + projections).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IrPlace {
    pub(crate) local: u32,
    pub(crate) projections: Vec<IrPlaceElem>,
}

/// One projection step on an [`IrPlace`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrPlaceElem {
    Deref,
    Field { index: u32, ty: TypeId },
    Index { local: u32 },
    /// Counted from the end only in a slice: the length of an array is known.
    ConstantIndex { offset: u64, from_end: bool },
    /// `ty` is the type of the elements that remain, which of an array is another array type.
    Subslice { from: u64, to: u64, from_end: bool, ty: TypeId },
    Downcast { variant: u32 },
    OpaqueCast { ty: TypeId },
}

/// A MIR operand.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrOperand {
    Copy(IrPlace),
    Move(IrPlace),
    Const(IrConst),
}

/// A const-evaluated value or static initializer, independent of `TyCtxt`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrConst {
    Zst,
    Bool(bool),
    Char(u32),
    Int { bits: u16, signed: bool, value: u128 },
    Float { bits: u16, raw_bits: u64 },
    Str(String),
    FnPtr(JsName),
    ClosureOnceFnPtr(JsName),
    /// A pointer of type `ty` to the static `name`, which is an `of`.
    StaticRef { name: JsName, ty: TypeId, of: TypeId },
    /// The little-endian bytes of a value of type `ty`, a pointer too, the runs of them that nothing
    /// was written to (from, to), and what the pointers among them point into.
    RawAlloc { bytes: Vec<u8>, unwritten: Vec<(u32, u32)>, relocs: Vec<IrReloc>, ty: TypeId },
    /// A constant that could not be extracted; reports a zombie only if lowered.
    Unsupported(String),
}

/// A pointer inside [`IrConst::RawAlloc`]. The bytes at `offset` are its offset into the target.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IrReloc {
    pub(crate) offset: u32,
    pub(crate) target: IrRelocTarget,
}

/// What a pointer inside [`IrConst::RawAlloc`] points into.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrRelocTarget {
    /// The static `name`, which is a `ty`.
    Static { name: JsName, ty: TypeId },
    Fn(JsName),
    ClosureOnceFn(JsName),
    Alloc { bytes: Vec<u8>, unwritten: Vec<(u32, u32)>, relocs: Vec<IrReloc>, align: u32 },
    /// The vtable `name`, for trait objects that are a `ty`.
    Vtable { name: JsName, ty: TypeId },
    /// Something without a JavaScript value; reported only if the constant is lowered.
    Unsupported(String),
}

/// A MIR rvalue.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrRvalue {
    Use(IrOperand),
    CopyForDeref(IrPlace),
    Ref {
        place: IrPlace,
        is_mut: bool,
    },
    RawPtr {
        place: IrPlace,
        is_mut: bool,
    },
    Reborrow {
        place: IrPlace,
    },
    BinaryOp {
        op: IrBinOp,
        lhs: IrOperand,
        rhs: IrOperand,
        lhs_ty: TypeId,
        rhs_ty: TypeId,
        res_ty: TypeId,
    },
    UnaryOp {
        op: IrUnOp,
        operand: IrOperand,
        ty: TypeId,
    },
    Cast {
        kind: IrCastKind,
        operand: IrOperand,
        from_ty: TypeId,
        to_ty: TypeId,
    },
    Discriminant {
        place: IrPlace,
        ty: TypeId,
    },
    Aggregate {
        kind: IrAggregateKind,
        operands: Vec<IrOperand>,
        ty: TypeId,
    },
    Repeat {
        operand: IrOperand,
        elem_ty: TypeId,
        count: u64,
    },
    Unsupported(String),
}

/// Binary operators mirrored from `rustc_middle::mir::BinOp`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum IrBinOp {
    Add,
    AddUnchecked,
    AddWithOverflow,
    Sub,
    SubUnchecked,
    SubWithOverflow,
    Mul,
    MulUnchecked,
    MulWithOverflow,
    Div,
    Rem,
    BitXor,
    BitAnd,
    BitOr,
    Shl,
    ShlUnchecked,
    Shr,
    ShrUnchecked,
    Eq,
    Lt,
    Le,
    Ne,
    Ge,
    Gt,
    Cmp,
    Offset,
}

/// Unary operators mirrored from `rustc_middle::mir::UnOp`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum IrUnOp {
    Not,
    Neg,
    PtrMetadata,
}

/// Cast kinds mirrored from `rustc_middle::mir::CastKind`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum IrCastKind {
    IntToInt,
    IntToFloat,
    FloatToInt,
    FloatToFloat,
    FnPtrToPtr,
    PtrToPtr,
    PointerExposeProvenance,
    PointerWithExposedProvenance,
    Transmute,
    /// A `transmute` of a pointer that only asks for its address (`ptr::is_mere_address`).
    Address,
    /// A `str`, as bytes nobody else has (`place::str_home`).
    OwnStr,
    Unsize { vtable: Option<JsName> },
    ReifyFnPointer(JsName),
    ClosureFnPointer(JsName),
    MutToConstPointer,
    ArrayToPointer,
    Unsupported(String),
}

/// Aggregate construction kinds.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum IrAggregateKind {
    Array,
    Tuple,
    Closure,
    Struct,
    Enum { variant: u32 },
    Union { active_field: u32 },
    Coroutine,
    RawPtr,
}

/// Resolved call target.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrCallee {
    Direct(JsName),
    Runtime(String),
    Indirect(IrOperand),
    Virtual { slot: usize },
    Intrinsic {
        name: String,
        type_args: Vec<TypeId>,
        /// The function to call if there is no lowering for it.
        body: Option<JsName>,
    },
    Marker { section: String, type_args: Vec<TypeId> },
    Nop,
    Unsupported(String),
}

impl IrCallee {
    /// The function of the program that this may call, if it is known which.
    pub(crate) fn function(&self) -> Option<&JsName> {
        match self {
            Self::Direct(name) | Self::Intrinsic { body: Some(name), .. } => Some(name),
            _ => None,
        }
    }
}

/// Basic block terminator. An assertion is a [`IrTerm::SwitchInt`] to a block that calls the panic.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrTerm {
    Goto(u32),
    SwitchInt {
        discr: IrOperand,
        discr_ty: TypeId,
        targets: Vec<(u128, u32)>,
        otherwise: u32,
    },
    Return,
    Unreachable,
    Drop {
        place: IrPlace,
        ty: TypeId,
        drop_fn: Option<JsName>,
        is_dyn: bool,
        target: u32,
    },
    Call {
        callee: IrCallee,
        is_rust_call: bool,
        args: Vec<IrOperand>,
        dest: IrPlace,
        target: Option<u32>,
        /// For a `#[track_caller]` callee.
        caller_loc: Option<IrCallerLoc>,
    },
}

impl IrTerm {
    /// The blocks that may run next.
    pub(crate) fn successors(&self) -> impl Iterator<Item = u32> + '_ {
        let (cases, last): (&[(u128, u32)], _) = match self {
            IrTerm::Goto(to) | IrTerm::Drop { target: to, .. } => (&[], Some(*to)),
            IrTerm::Call { target, .. } => (&[], *target),
            IrTerm::SwitchInt { targets, otherwise, .. } => (targets, Some(*otherwise)),
            IrTerm::Return | IrTerm::Unreachable => (&[], None),
        };
        cases.iter().map(|(_, to)| *to).chain(last)
    }
}

/// What a `#[track_caller]` callee is told it was called from.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum IrCallerLoc {
    /// What this function was told itself, because it is one of them.
    Own,
    At { file: String, line: u32, column: u32 },
}
