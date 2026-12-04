# `nativeview-media-fit`

Zero-platform-dependency shared media fit, sampling, and aspect-preserving placement module (`packages/modules/media-fit`).

Provides:
- Canonical `ImageFit` and `ImageSampling` `WordEnum` value sets emitted once across C/C++, Swift, Java, Dart, and TypeScript via `[package.metadata.nativeview].shared_value_sets`.
- Pure aspect-preserving placement (`compute_placement`, `compute_placement_scaled`, `unclipped_image_dest_rect`), scaled dimension rounding (`compute_scaled_dimensions`), and resampling resolution (`resolve_sampling_mode`, `compute_matrix_sampling_flags`).
- Cross-language host helper leaves under `apple/`, `cxx/`, `dart/`, and `android/`.
