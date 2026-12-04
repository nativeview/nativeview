import init, { start_app_scene_demo } from "./pkg/nativeview_app_scene_demo.js";

async function boot() {
  try {
    await init();
    window.__nvAppSceneDemo = start_app_scene_demo("app", "popover");
  } catch (err) {
    const el = document.getElementById("app");
    if (el) el.textContent = `Boot failed: ${err}`;
  }
}

boot();
