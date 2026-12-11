# `nativeview-progress-tui`

Terminal (`TuiBackend`) leaf adapter for `nv.progress` (`nativeview-progress`).

Registers [`ProgressTuiSystem`] (`TuiTableSystem`) and [`ProgressTuiMeasureHook`] (cell-multiple
intrinsic sizing) onto `TuiBackend`.

## Usage

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_progress_tui::register_on(&mut backend);
```

## Capabilities

- Determinate linear bars with eighth-cell fractional block precision (`▏▎▍▌▋▊▉█`) and framed caps
  (`▕████▎░░░▏`)
- Indeterminate animated sliding bar and compact circular/spinner variant (`○◔◑◕●` / Braille)
- Timer-interval and `counts_down` evaluation matching `ProgressRef::fraction_at`
- Defers (`return false`) when visual children are present
