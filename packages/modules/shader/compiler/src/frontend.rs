//! WGSL and WESL frontend parsing, virtual/filesystem module resolution, conditional compilation,
//! and Naga IR validation.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeSet;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Component, Path, PathBuf};

use naga::valid::{Capabilities, ValidationFlags, Validator};
#[cfg(not(target_arch = "wasm32"))]
use wesl::resolver::Resolver;
use wesl::resolver::VirtualResolver;
use wesl::syntax::{ModulePath, PathOrigin};

use crate::emit::emit_targets;
use crate::reflect::reflect_fragment_module;
#[cfg(not(target_arch = "wasm32"))]
use crate::CompiledShaderWithDeps;
use crate::{CompileError, CompileOptions, CompiledShader};

/// Compiles a single-file WGSL fragment shader into all targets requested by `opts`.
pub fn compile_wgsl(source: &str, opts: &CompileOptions) -> Result<CompiledShader, CompileError> {
    if opts.targets.is_empty() {
        return Err(CompileError::EmptyTargetMask);
    }

    let module = naga::front::wgsl::parse_str(source)
        .map_err(|err| CompileError::WgslParse(err.emit_to_string(source)))?;

    let mut validator = Validator::new(ValidationFlags::all(), Capabilities::empty());
    let module_info = validator
        .validate(&module)
        .map_err(|err| CompileError::Validation(err.emit_to_string(source)))?;

    let (reflection, contract) = reflect_fragment_module(&module)?;
    let shader_source = emit_targets(&module, &module_info, &reflection, &contract, opts.targets)?;
    shader_source
        .validate_targets()
        .map_err(CompileError::SourceValidation)?;

    Ok(CompiledShader {
        source: shader_source,
        reflection,
        wgsl_resolved: source.to_owned(),
    })
}

/// Compiles a multi-module WESL fragment shader from an in-memory module map (works on both
/// native targets and `wasm32-unknown-unknown`).
///
/// Module keys and `entry_module` accept WESL paths (`"package::noise::perlin"`, `"noise::perlin"`)
/// or relative slash-separated paths (`"noise/perlin.wesl"`, `"main.wgsl"`).
pub fn compile_wesl_virtual(
    entry_module: &str,
    modules: &BTreeMap<String, String>,
    opts: &CompileOptions,
) -> Result<CompiledShader, CompileError> {
    if opts.targets.is_empty() {
        return Err(CompileError::EmptyTargetMask);
    }

    let entry_path = parse_virtual_module_path(entry_module)?;
    let mut resolver = VirtualResolver::new();
    let mut seen_paths = HashSet::with_capacity(modules.len());
    for (key, src) in modules {
        let mod_path = parse_virtual_module_path(key)?;
        if !seen_paths.insert(mod_path.to_string()) {
            return Err(CompileError::Wesl(format!(
                "duplicate WESL module path `{mod_path}` (from key `{key}`)"
            )));
        }
        resolver.add_module(mod_path, Cow::Borrowed(src.as_str()));
    }

    let wesl_opts = build_wesl_options(opts);
    let linked = wesl::compile(&entry_path, &wesl_opts, &resolver)
        .map_err(|err| CompileError::Wesl(err.to_string()))?;

    let wgsl_resolved = linked.to_string();
    compile_wgsl(&wgsl_resolved, opts)
}

/// Compiles a filesystem-backed WESL/WGSL fragment shader rooted at `root_dir`, returning both the
/// compiled multi-target shader and the deterministic sorted list of every `.wesl`/`.wgsl` file
/// resolved during compilation.
#[cfg(not(target_arch = "wasm32"))]
pub fn compile_wesl_file(
    entry_path: &Path,
    root_dir: &Path,
    opts: &CompileOptions,
) -> Result<CompiledShaderWithDeps, CompileError> {
    if opts.targets.is_empty() {
        return Err(CompileError::EmptyTargetMask);
    }

    let abs_root = std::fs::canonicalize(root_dir).map_err(|err| {
        CompileError::Io(format!(
            "shader root `{}` not found or inaccessible: {err}",
            root_dir.display()
        ))
    })?;
    let candidate_entry = if entry_path.is_absolute() {
        entry_path.to_path_buf()
    } else {
        let joined = root_dir.join(entry_path);
        if joined.exists() || joined.symlink_metadata().is_ok() {
            joined
        } else if entry_path.exists() || entry_path.symlink_metadata().is_ok() {
            entry_path.to_path_buf()
        } else {
            return Err(CompileError::Io(format!(
                "shader entry file `{}` not found (checked `{}` and `{}`)",
                entry_path.display(),
                joined.display(),
                entry_path.display()
            )));
        }
    };
    let abs_entry = std::fs::canonicalize(&candidate_entry).map_err(|err| {
        CompileError::Io(format!(
            "shader entry file `{}` not found or inaccessible: {err}",
            candidate_entry.display()
        ))
    })?;

    let rel_entry = abs_entry.strip_prefix(&abs_root).map_err(|_| {
        CompileError::Io(format!(
            "entry file `{}` is outside shader root `{}`",
            abs_entry.display(),
            abs_root.display()
        ))
    })?;
    let entry_mod_path = fs_rel_path_to_module_path(rel_entry)?;

    let resolver = TrackingFileResolver::new(abs_root);
    let wesl_opts = build_wesl_options(opts);
    let linked = wesl::compile(&entry_mod_path, &wesl_opts, &resolver)
        .map_err(|err| CompileError::Wesl(err.to_string()))?;

    let wgsl_resolved = linked.to_string();
    let compiled = compile_wgsl(&wgsl_resolved, opts)?;
    let dependencies = resolver.into_dependencies();

    Ok(CompiledShaderWithDeps {
        compiled,
        dependencies,
    })
}

fn build_wesl_options(opts: &CompileOptions) -> wesl::CompileOptions {
    let mut features = wesl::Features::new();
    for (name, &enabled) in &opts.features {
        features.set(name, enabled);
    }
    wesl::CompileOptions {
        imports: true,
        condcomp: true,
        visibility: true,
        strip: true,
        validate: true,
        sourcemap: true,
        mangle_main: false,
        features,
        ..wesl::CompileOptions::default()
    }
}

fn parse_virtual_module_path(raw: &str) -> Result<ModulePath, CompileError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CompileError::Wesl("module path cannot be empty".to_owned()));
    }

    let stripped = trimmed
        .strip_prefix("package::")
        .or_else(|| trimmed.strip_prefix("::"))
        .or_else(|| trimmed.strip_prefix("./"))
        .or_else(|| trimmed.strip_prefix('/'))
        .unwrap_or(trimmed);

    if stripped.is_empty() || stripped == "package" {
        return Ok(ModulePath::new_root());
    }

    let without_ext = stripped
        .strip_suffix(".wesl")
        .or_else(|| stripped.strip_suffix(".wgsl"))
        .unwrap_or(stripped);

    let mut components = Vec::new();
    for segment in without_ext.split("::") {
        for part in segment.split(['/', '\\']) {
            if part.is_empty() || part == "." {
                continue;
            }
            if part == ".." || !is_valid_module_ident(part) {
                return Err(CompileError::Wesl(format!(
                    "invalid WESL module path component `{part}` in `{raw}`"
                )));
            }
            components.push(part.to_owned());
        }
    }

    if components.len() == 1 && components[0] == "package" {
        return Ok(ModulePath::new_root());
    }
    if components.is_empty() {
        return Err(CompileError::Wesl(format!(
            "invalid empty WESL module path `{raw}`"
        )));
    }
    Ok(ModulePath::new(PathOrigin::Absolute, components))
}

fn is_valid_module_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'_')
}

#[cfg(not(target_arch = "wasm32"))]
fn fs_rel_path_to_module_path(rel: &Path) -> Result<ModulePath, CompileError> {
    let mut parts = Vec::new();
    let mut iter = rel.components().peekable();
    while let Some(comp) = iter.next() {
        let is_last = iter.peek().is_none();
        match comp {
            Component::CurDir => continue,
            Component::Normal(os) => {
                let Some(s) = os.to_str() else {
                    return Err(CompileError::Io(format!(
                        "non-UTF-8 path component in `{}`",
                        rel.display()
                    )));
                };
                let seg = if is_last {
                    s.strip_suffix(".wesl")
                        .or_else(|| s.strip_suffix(".wgsl"))
                        .unwrap_or(s)
                } else {
                    s
                };
                if !is_valid_module_ident(seg) {
                    return Err(CompileError::Wesl(format!(
                        "invalid WESL module identifier `{seg}` derived from `{}`",
                        rel.display()
                    )));
                }
                parts.push(seg.to_owned());
            }
            _ => {
                return Err(CompileError::Io(format!(
                    "unsupported relative path component in `{}`",
                    rel.display()
                )));
            }
        }
    }
    if parts.len() == 1 && parts[0] == "package" {
        return Ok(ModulePath::new_root());
    }
    if parts.is_empty() {
        return Err(CompileError::Io(format!(
            "cannot derive WESL module path from `{}`",
            rel.display()
        )));
    }
    Ok(ModulePath::new(PathOrigin::Absolute, parts))
}

#[cfg(not(target_arch = "wasm32"))]
struct TrackingFileResolver {
    abs_root: PathBuf,
    inner: wesl::resolver::FileResolver,
    deps: RefCell<BTreeSet<PathBuf>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl TrackingFileResolver {
    fn new(abs_root: PathBuf) -> Self {
        let inner = wesl::resolver::FileResolver::new(&abs_root);
        Self {
            abs_root,
            inner,
            deps: RefCell::new(BTreeSet::new()),
        }
    }

    fn into_dependencies(self) -> Vec<PathBuf> {
        self.deps.into_inner().into_iter().collect()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Resolver for TrackingFileResolver {
    fn resolve_source<'a>(
        &'a self,
        path: &ModulePath,
    ) -> Result<Cow<'a, str>, wesl::error::ResolveError> {
        let fs_path = self.inner.fs_path(path)?;
        let canon = std::fs::canonicalize(&fs_path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                wesl::error::ResolveError::FileNotFound(fs_path.clone(), err.to_string())
            } else {
                wesl::error::ResolveError::Io(err)
            }
        })?;
        if !canon.starts_with(&self.abs_root) {
            return Err(wesl::error::ResolveError::FileEscapesRoot(
                canon,
                self.abs_root.clone(),
            ));
        }
        let src = std::fs::read_to_string(&canon).map_err(wesl::error::ResolveError::Io)?;
        self.deps.borrow_mut().insert(canon);
        Ok(Cow::Owned(src))
    }

    fn display_name(&self, path: &ModulePath) -> Option<String> {
        self.inner.display_name(path)
    }

    fn fs_path(&self, module_path: &ModulePath) -> Result<PathBuf, wesl::error::ResolveError> {
        self.inner.fs_path(module_path)
    }

    fn module_path(&self, fs_path: &Path) -> Result<ModulePath, wesl::error::ResolveError> {
        self.inner.module_path(fs_path)
    }

    fn canonical_path(&self, path: &ModulePath) -> ModulePath {
        self.inner.canonical_path(path)
    }
}
