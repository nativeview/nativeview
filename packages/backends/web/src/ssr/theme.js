(() => {
  const root = document.documentElement;
  const read = key => {
    try { return localStorage.getItem("nv-" + key); } catch { return null; }
  };
  const matches = query => typeof matchMedia === "function" && matchMedia(query).matches;
  const mode = read("theme-mode") || root.dataset.themeMode;
  const pinned = mode === "dark" || mode === "light";
  const scheme = pinned ? mode : matches("(prefers-color-scheme: dark)") ? "dark" : "light";
  const contrast = matches("(prefers-contrast: more)");
  if (pinned) root.dataset.themeMode = mode;
  else delete root.dataset.themeMode;
  root.dataset.nvAppearance = scheme + (contrast ? "-hc" : "");
  root.dataset.polarity = (contrast ? "high-contrast-" : "") + scheme;
  root.classList.toggle("dark", scheme === "dark");
  root.classList.toggle("light", scheme === "light");
  root.style.colorScheme = scheme;
  for (const key of ["skin", "brand"]) {
    const value = read(key);
    if (value && /^[a-zA-Z0-9_-]{1,128}$/.test(value)) root.dataset[key] = value;
  }
})();
