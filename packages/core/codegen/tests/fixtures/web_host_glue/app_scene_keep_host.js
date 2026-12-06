// Mock host of the app-scene spec that keeps the spec it opens (`app_scene_keep_then_overwrite`).
export function createAppSceneHost() {
  return { openSurface: (spec) => { globalThis.__nvAppSceneKept = spec; return 1; } };
}
