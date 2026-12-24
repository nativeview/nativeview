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
    ConstantIndex { offset: u64, min_length: u64, from_end: bool },
    Subslice { from: u64, to: u64, from_end: bool },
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
    StaticRef { name: JsName, ty: TypeId },
    /// Raw little-endian bytes + pointer relocations for promoted/aggregate constants.
    RawAlloc { bytes: Vec<u8>, relocs: Vec<IrReloc>, ty: TypeId },
    /// A constant that could not be extracted; reports a zombie only if lowered.
    Unsupported(String),
}

/// A pointer relocation inside [`IrConst::RawAlloc`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IrReloc {
    pub(crate) offset: u32,
    pub(crate) target: IrRelocTarget,
}

/// Target of a pointer relocation inside [`IrConst::RawAlloc`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum IrRelocTarget {
    Static(JsName),
    Fn(JsName),
    ClosureOnceFn(JsName),
    Alloc { bytes: Vec<u8>, relocs: Vec<IrReloc> },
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
    Intrinsic { name: String, type_args: Vec<TypeId> },
    Marker { section: String, type_args: Vec<TypeId> },
    Nop,
    Unsupported(String),
}

/// Basic block terminator.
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
        caller_loc: Option<(String, u32, u32)>,
    },
    Assert {
        cond: IrOperand,
        expected: bool,
        msg: String,
        target: u32,
    },
}

/// Which blocks execution can reach from the entry block.
pub fn reachable_blocks(blocks: &[IrBlock]) -> Vec<bool> {
    let n = blocks.len();
    let mut seen = vec![false; n];
    if n == 0 {
        return seen;
    }
    let mut queue = std::collections::VecDeque::new();
    seen[0] = true;
    queue.push_back(0usize);
    let visit = |t: u32, seen: &mut [bool], q: &mut std::collections::VecDeque<usize>| {
        let idx = t as usize;
        if idx < n && !seen[idx] {
            seen[idx] = true;
            q.push_back(idx);
        }
    };
    while let Some(idx) = queue.pop_front() {
        match &blocks[idx].term {
            IrTerm::Goto(t) | IrTerm::Drop { target: t, .. } | IrTerm::Assert { target: t, .. } => {
                visit(*t, &mut seen, &mut queue);
            }
            IrTerm::Call { target: Some(t), .. } => visit(*t, &mut seen, &mut queue),
            IrTerm::SwitchInt { targets, otherwise, .. } => {
                for &(_, t) in targets {
                    visit(t, &mut seen, &mut queue);
                }
                visit(*otherwise, &mut seen, &mut queue);
            }
            IrTerm::Return | IrTerm::Unreachable | IrTerm::Call { target: None, .. } => {}
        }
    }
    seen
}
