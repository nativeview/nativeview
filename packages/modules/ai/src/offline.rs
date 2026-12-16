//! Offline on-device model abstraction inspired by `react-native-executorch`.
//!
//! Apps describe local model artifacts via [`OfflineModelSpec`] and plug in any
//! [`OfflineModelRuntime`] implementation (such as ExecuTorch, llama.cpp, or ONNX Runtime) to
//! expose it as a first-class [`AiProvider`] inside [`crate::AiRouter`].

use std::path::PathBuf;
use std::sync::Arc;

use crate::provider::{AiProvider, BoxFuture};
use crate::spec::{
    AiAvailability, AiCapabilities, AiGenerationRequest, AiGenerationResponse,
};
use crate::AiError;

/// Descriptor for a locally stored on-device model bundle (e.g. `.pte` program + tokenizer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineModelSpec {
    /// Logical model identifier (e.g. `"llama-3.2-1b-instruct-q4"`).
    pub model_id: String,
    /// Path to the model binary/weights file (e.g. `.pte`, `.gguf`, `.onnx`).
    pub model_path: PathBuf,
    /// Path to the tokenizer definition file (e.g. `tokenizer.json`, `tokenizer.model`).
    pub tokenizer_path: PathBuf,
    /// Maximum context window length in tokens.
    pub context_window: u32,
}

impl OfflineModelSpec {
    /// Creates a new offline model specification.
    #[must_use]
    pub fn new(
        model_id: impl Into<String>,
        model_path: impl Into<PathBuf>,
        tokenizer_path: impl Into<PathBuf>,
        context_window: u32,
    ) -> Self {
        Self {
            model_id: model_id.into(),
            model_path: model_path.into(),
            tokenizer_path: tokenizer_path.into(),
            context_window,
        }
    }

    /// Returns `true` when both the model and tokenizer files exist on disk.
    #[must_use]
    pub fn assets_present(&self) -> bool {
        self.model_path.is_file() && self.tokenizer_path.is_file()
    }
}

/// Pluggable local inference runtime (ExecuTorch, llama.cpp, MLX, etc.) backing
/// [`OfflineModelProvider`].
pub trait OfflineModelRuntime: Send + Sync {
    /// Human-readable runtime name (e.g. `"executorch"`, `"llama-cpp"`).
    fn runtime_name(&self) -> &str;

    /// Reports whether the runtime is ready to execute `spec`.
    fn is_ready(&self, spec: &OfflineModelSpec) -> bool {
        spec.assets_present()
    }

    /// Executes text generation locally against `spec`.
    fn generate(
        &self,
        spec: &OfflineModelSpec,
        req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>>;
}

/// [`AiProvider`] backed by a local [`OfflineModelSpec`] and pluggable [`OfflineModelRuntime`].
pub struct OfflineModelProvider {
    id: String,
    spec: OfflineModelSpec,
    runtime: Arc<dyn OfflineModelRuntime>,
}

impl OfflineModelProvider {
    /// Creates a new offline model provider.
    #[must_use]
    pub fn new<R: OfflineModelRuntime + 'static>(spec: OfflineModelSpec, runtime: R) -> Self {
        let id = format!("offline:{}:{}", runtime.runtime_name(), spec.model_id);
        Self {
            id,
            spec,
            runtime: Arc::new(runtime),
        }
    }

    /// Creates a new offline model provider from an `Arc<dyn OfflineModelRuntime>`.
    #[must_use]
    pub fn from_arc(spec: OfflineModelSpec, runtime: Arc<dyn OfflineModelRuntime>) -> Self {
        let id = format!("offline:{}:{}", runtime.runtime_name(), spec.model_id);
        Self { id, spec, runtime }
    }

    /// Returns the underlying [`OfflineModelSpec`].
    #[must_use]
    pub const fn spec(&self) -> &OfflineModelSpec {
        &self.spec
    }
}

impl AiProvider for OfflineModelProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> AiCapabilities {
        AiCapabilities {
            on_device: true,
            supports_remote: false,
            supports_text_generation: true,
            supports_smart_reply: true,
            supports_streaming: false,
            backend_name: self.id.clone(),
        }
    }

    fn availability(&self) -> BoxFuture<'_, AiAvailability> {
        let ready = self.runtime.is_ready(&self.spec);
        let has_files = self.spec.assets_present();
        Box::pin(async move {
            if ready {
                AiAvailability::Available
            } else if !has_files {
                AiAvailability::Downloadable
            } else {
                AiAvailability::Unavailable
            }
        })
    }

    fn generate(
        &self,
        req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        if !self.runtime.is_ready(&self.spec) {
            return Box::pin(async {
                Err(AiError::Unavailable(
                    "offline model assets or runtime not ready".into(),
                ))
            });
        }
        self.runtime.generate(&self.spec, req)
    }
}

/// Optional ExecuTorch runtime wiring (`executorch` Cargo feature, non-wasm32 targets).
///
/// Enabling the `executorch` feature links the `executorch` crate without forcing C++
/// `libexecutorch` on default builds.
#[cfg(all(feature = "executorch", not(target_arch = "wasm32")))]
pub mod executorch_runtime {
    use super::*;

    /// [`OfflineModelRuntime`] backed by the `executorch` crate for `.pte` programs.
    #[derive(Debug, Default, Clone, Copy)]
    pub struct ExecuTorchRuntime;

    impl OfflineModelRuntime for ExecuTorchRuntime {
        fn runtime_name(&self) -> &str {
            "executorch"
        }

        fn is_ready(&self, spec: &OfflineModelSpec) -> bool {
            spec.assets_present()
                && spec
                    .model_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pte"))
        }

        fn generate(
            &self,
            spec: &OfflineModelSpec,
            _req: AiGenerationRequest,
        ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
            let model_path = spec.model_path.clone();
            Box::pin(async move {
                let _data_loader = executorch::data_loader::FileDataLoader::from_path(&model_path)
                    .map_err(|err| {
                        AiError::Backend(format!("ExecuTorch failed to open .pte: {err:?}"))
                    })?;
                Err(AiError::Unsupported(
                    "ExecuTorch program loaded; attach a model-specific tokenizer/decoder loop"
                        .into(),
                ))
            })
        }
    }
}
