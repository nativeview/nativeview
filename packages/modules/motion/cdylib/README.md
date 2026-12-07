# `nativeview-motion-cdylib` (`libnv_motion`)

Dynamically loadable C-ABI plugin crate (`libnv_motion.{dylib,so,dll}`) re-exporting `nativeview-motion`'s `DeclarativeMotionTickHook` entry points (`nv_motion_declarative_hook_vtable`, `nv_motion_declarative_hook_create`, `nv_motion_install_declarative_hook`).

## Usage

- Native host shells (C++, Swift, Dart/Flutter, JNI) load `libnv_motion` and register `DeclarativeMotionTickHook` onto any live `NvRuntimeHandle` via the module-free `NvRuntimeApi::add_tick_hook` C-ABI slot.
- Keeping the `cdylib` in a dedicated leaf avoids overwriting the shared library output across Cargo feature-unification builds of `nativeview-motion`.
