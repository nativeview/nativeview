//! Shared `#[batchable]` command-buffer lowering model (`DirectBatchSpec`) consumed across all
//! target language emitters so every language agrees on opcodes, unified error channels, reply
//! flags, and wire encodings.

use crate::model::direct::{DirectErrKind, DirectReturnSpec};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};

/// Lowered metadata for one `#[batchable]` method inside a direct-FFI module.
#[derive(Debug, Clone)]
pub struct DirectBatchMethodSpec<'a> {
    /// Underlying hybrid method specification.
    pub method: &'a HybridMethodSpec,
    /// 1-based method opcode matching `NV_MOD_<UPPER>_METHOD_<NAME>`.
    pub opcode: u16,
    /// Lowered direct return contract for this method.
    pub ret: DirectReturnSpec,
    /// Unwrapped success payload type (`Void` for unit-returning methods).
    pub ok_ty: &'a HybridType,
    /// True iff this method produces a non-void reply entry in the batch reply table.
    pub has_reply: bool,
}

/// Complete lowered batch contract for a `binding = "direct"` module with `>= 1` `#[batchable]` method.
#[derive(Debug, Clone)]
pub struct DirectBatchSpec<'a> {
    /// Owning direct-FFI module specification.
    pub module: &'a HybridModuleSpec,
    /// Lowered batchable methods in declaration order.
    pub methods: Vec<DirectBatchMethodSpec<'a>>,
    /// True iff at least one batchable method returns a non-void Ok payload.
    pub has_replies: bool,
    /// Unified error channel (`ModStatus`, `CustomEnum(name)`, or `String`; all-infallible
    /// `impl = "rust"` modules normalize to `ModStatus`).
    pub err_kind: DirectErrKind,
}

impl<'a> DirectBatchSpec<'a> {
    /// Returns `Some(DirectBatchSpec)` iff `m` has at least one `#[batchable]` method.
    pub fn from_module(m: &'a HybridModuleSpec, spec: &HybridFileSpec) -> Option<Self> {
        let mut methods = Vec::new();
        let mut has_replies = false;
        let mut err_kind: Option<DirectErrKind> = None;

        for (idx, method) in m.methods.iter().enumerate() {
            if !method.batchable {
                continue;
            }
            let ret = DirectReturnSpec::classify(method, spec);
            let ok_ty = ret.ok_hybrid_type(method);
            let has_reply = !matches!(ok_ty, HybridType::Void);
            has_replies |= has_reply;
            if err_kind.is_none() && ret.err != DirectErrKind::None {
                err_kind = Some(ret.err.clone());
            }
            methods.push(DirectBatchMethodSpec {
                method,
                opcode: (idx + 1) as u16,
                ret,
                ok_ty,
                has_reply,
            });
        }
        if methods.is_empty() {
            return None;
        }
        Some(Self {
            module: m,
            methods,
            has_replies,
            err_kind: err_kind.unwrap_or(DirectErrKind::ModStatus),
        })
    }

    /// True iff the C-ABI `submit_batch` signature carries `(on_err: NvBytesSink, err_ctx: void*)`.
    #[inline]
    pub fn uses_err_sink(&self) -> bool {
        self.err_kind == DirectErrKind::String
    }

    /// True iff any batchable method takes a borrowed `String` or `Bytes` parameter.
    #[inline]
    pub fn any_borrowed_param(&self) -> bool {
        self.methods.iter().any(|bm| {
            bm.method
                .params
                .iter()
                .any(|p| matches!(p.ty, HybridType::String | HybridType::Bytes))
        })
    }
}
