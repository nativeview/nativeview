//! `rustc_codegen_js` — an out-of-tree rustc codegen backend that lowers monomorphized MIR to
//! JavaScript.
//!
//! Plug-in mechanics are modeled on `rustc_codegen_cranelift` (`src/lib.rs`): the crate is a
//! `dylib` exposing `__rustc_codegen_backend`, and `codegen_crate` delegates to
//! `rustc_codegen_ssa::base::codegen_crate` so rustc drives monomorphization, partitioning and
//! output-file bookkeeping for us. The "object file" we write is the JavaScript text.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![feature(rustc_private)]

extern crate rustc_abi;
extern crate rustc_ast;
extern crate rustc_codegen_ssa;
extern crate rustc_data_structures;
extern crate rustc_errors;
extern crate rustc_hashes;
extern crate rustc_attr_ir;
extern crate rustc_hir;
extern crate rustc_structures;
extern crate rustc_metadata;
extern crate rustc_middle;
extern crate rustc_session;
extern crate rustc_span;
extern crate rustc_symbol_mangling;
extern crate rustc_target;

// Linking against rustc_driver prevents duplicating functions and statics that are already part of
// the host rustc process (cg_clif src/lib.rs:29-31).
#[allow(unused_extern_crates)]
extern crate rustc_driver;

use std::any::Any;
use std::sync::{Arc, OnceLock};

use rustc_codegen_ssa::traits::CodegenBackend;
use rustc_codegen_ssa::{CompiledModules, CrateInfo, TargetConfig};
use rustc_data_structures::unord::UnordSet;
use rustc_metadata::EncodedMetadata;
use rustc_middle::dep_graph::IncrCompSession;
use rustc_middle::ty::TyCtxt;
use rustc_session::{CodegenBackendInit, EarlySession, Session};
use rustc_session::config::OutputFilenames;
use rustc_span::{Symbol, sym};
use rustc_target::spec::{Arch, Os};

mod abi;
mod alloc_support;
mod base;
mod body;
mod cgu;
mod classify;
mod constant;
mod copy;
mod driver;
mod dts;
mod intrinsics;
mod interop;
mod ir;
mod item;
mod jsast;
mod link;
mod lower;
mod minify;
mod names;
mod naming;
mod numeric;
mod opts;
mod place;
mod ptr;
mod ring;
mod rvalue;
mod sourcemap;
mod unsize;
mod value;
mod vtable;
mod wbg;

pub struct JsCodegenBackend {
    /// Where this crate's outputs go. `join_codegen` and `perform_lto` no longer receive them, and
    /// the standalone `--emit=obj` program is pruned in `perform_lto`, so they are kept from
    /// `codegen_crate`.
    outputs: OnceLock<Arc<OutputFilenames>>,
}

impl JsCodegenBackend {
    /// `--emit=obj` with no link step never reaches `CodegenBackend::link`, but the object it
    /// leaves behind *is* the program `scripts/compile.sh` runs. Prune it once the modules are
    /// final, so the one crate case gets the same dead-code elimination and zombie reporting as a
    /// real link.
    fn prune_standalone(&self, sess: &Session, modules: &CompiledModules) {
        if let (true, Some(outputs)) = (link::is_standalone_object(sess), self.outputs.get()) {
            link::prune_objects(sess, outputs, modules);
        }
    }
}

impl CodegenBackend for JsCodegenBackend {
    fn name(&self) -> &'static str {
        "js"
    }

    fn init(&mut self, sess: &EarlySession) -> (CodegenBackendInit, TargetConfig) {
        use rustc_session::config::LtoCli;

        opts::init(sess);

        match (sess.target.requires_lto, sess.early_lto()) {
            (true, _) | (false, LtoCli::Yes | LtoCli::Fat | LtoCli::NoParam | LtoCli::Thin) => {
                sess.dcx().fatal("LTO is not supported by rustc_codegen_js")
            }
            (false, LtoCli::Unspecified | LtoCli::No) => {}
        }

        // We never emit machine code, but rustc still checks that the target's ABI-required
        // features are enabled and warns otherwise, so report the mandated ones (cg_clif
        // src/lib.rs). WebAssembly, the backend's own target, has none.
        let target_features = match sess.target.arch {
            Arch::X86_64 if sess.target.os != Os::None => {
                vec![sym::fxsr, sym::sse, sym::sse2, Symbol::intern("x87")]
            }
            Arch::AArch64 => match &sess.target.os {
                Os::None => vec![],
                Os::MacOs => {
                    vec![sym::neon, Symbol::intern("fp-armv8"), sym::aes, sym::sha2, sym::sha3]
                }
                _ => vec![sym::neon],
            },
            _ => vec![],
        };

        let init = CodegenBackendInit { thin_lto_supported: false, ..Default::default() };
        // JavaScript has no `f16` or `f128`.
        let config = TargetConfig {
            rust_target_features: UnordSet::from_iter(target_features),
            has_reliable_f16: false,
            has_reliable_f16_math: false,
            has_reliable_f16b: false,
            has_reliable_f128: false,
            has_reliable_f128_math: false,
        };
        (init, config)
    }

    fn target_cpu(&self, sess: &Session) -> String {
        match sess.opts.cg.target_cpu {
            Some(ref name) => name,
            None => sess.target.cpu.as_ref(),
        }
        .to_owned()
    }

    fn print_version(&self) {
        println!("rustc_codegen_js version {}", env!("CARGO_PKG_VERSION"));
    }

    fn codegen_crate(&self, tcx: TyCtxt<'_>) -> Box<dyn Any> {
        if tcx.sess.codegen_units().as_usize() > 1 {
            // More than one CGU still codegens fine, but rustc refuses to copy several object
            // files onto a single `-o` path, so the .js output would go missing.
            tcx.dcx().warn(
                "rustc_codegen_js expects `-Ccodegen-units=1`; with more than one codegen unit \
                 rustc will not copy the emitted JavaScript to the `-o` path",
            );
        }
        let _ = self.outputs.set(tcx.output_filenames(()).clone());
        Box::new(rustc_codegen_ssa::base::codegen_crate(driver::JsDriver, tcx))
    }

    fn join_codegen(
        &self,
        ongoing_codegen: Box<dyn Any>,
        sess: &Session,
        incr_comp_session: Option<&mut IncrCompSession>,
    ) -> Box<dyn Any> {
        let joined = ongoing_codegen
            .downcast::<rustc_codegen_ssa::back::write::OngoingCodegen<driver::JsDriver>>()
            .expect("rustc hands back the OngoingCodegen `codegen_crate` returned")
            .join(sess, incr_comp_session);
        // Without LTO the modules are already final here and `perform_lto` is never called.
        if let Some(modules) = compiled_modules(&*joined) {
            self.prune_standalone(sess, modules);
        }
        joined
    }

    fn perform_lto(
        &self,
        pending_lto: Box<dyn Any>,
        sess: &Session,
        incr_comp_session: Option<&mut IncrCompSession>,
        crate_info: &CrateInfo,
    ) -> CompiledModules {
        let modules = pending_lto
            .downcast::<rustc_codegen_ssa::back::write::PendingLto<driver::JsDriver>>()
            .expect("rustc hands back the PendingLto `join_codegen` returned")
            .perform_lto(sess, incr_comp_session, crate_info);

        self.prune_standalone(sess, &modules);
        modules
    }

    fn link(
        &self,
        sess: &Session,
        compiled_modules: CompiledModules,
        crate_info: CrateInfo,
        metadata: EncodedMetadata,
        outputs: &OutputFilenames,
    ) {
        link::link(sess, compiled_modules, crate_info, metadata, outputs);
    }
}

/// The final modules inside what `join_codegen` returns, when no LTO step follows it.
#[expect(
    clippy::disallowed_methods,
    reason = "rustc's CodegenBackend API hands the joined modules back type-erased"
)]
fn compiled_modules(joined: &dyn Any) -> Option<&CompiledModules> {
    joined.downcast_ref::<CompiledModules>()
}

/// Entry point for the hot-plugged backend (`-Zcodegen-backend=<this dylib>`).
#[unsafe(no_mangle)]
pub fn __rustc_codegen_backend() -> Box<dyn CodegenBackend> {
    Box::new(JsCodegenBackend { outputs: OnceLock::new() })
}
