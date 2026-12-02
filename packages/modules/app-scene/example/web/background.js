// Manifest V3 service worker for NVE App Scene Demo browser extension.
// Configures default action badge styling on extension installation.

const ext = typeof chrome !== "undefined" ? chrome : globalThis.browser;

if (ext && ext.runtime && ext.runtime.onInstalled) {
  ext.runtime.onInstalled.addListener(() => {
    if (ext.action && typeof ext.action.setBadgeBackgroundColor === "function") {
      ext.action.setBadgeBackgroundColor({ color: "#2563eb" });
    }
  });
}
