/**
 * Client-side `?ssr=1` pre-hydration demo & E2E verification harness loaded lazily by
 * `hosts/web-shell/index.html` only when `?ssr=1` or `?ssr=true` is requested.
 */

export async function preRenderSsrDemo(wasmMod, slug, appEl) {
	let ssrMod = wasmMod;
	if (typeof ssrMod.render_web_app_ssr_bundle !== "function") {
		// Production bundles omit SSR code; load the dev bundle solely to synthesize server SSR HTML.
		const devUrl = new URL("./pkg/dev/", window.location.href);
		const manifestRes = await fetch(new URL("manifest.json", devUrl), { cache: "no-cache" });
		if (!manifestRes.ok) throw new Error(`pkg/dev/manifest.json: HTTP ${manifestRes.status}`);
		const manifest = await manifestRes.json();
		const wasmResponse = fetch(new URL(manifest.wasm, devUrl));
		wasmResponse.catch(() => {});
		ssrMod = await import(new URL(manifest.js, devUrl).href);
		await ssrMod.default({ module_or_path: wasmResponse });
	}
	const ssr = ssrMod.render_web_app_ssr_bundle(slug);
	const baseStyle = document.createElement("style");
	baseStyle.setAttribute("data-nv-base", "");
	baseStyle.textContent = ssr.base_css;
	const ssrStyle = document.createElement("style");
	ssrStyle.setAttribute("data-nv-ssr", "");
	ssrStyle.setAttribute("data-nv-hashes", ssr.rule_hashes_csv);
	ssrStyle.textContent = ssr.style_css;
	document.head.append(baseStyle, ssrStyle);
	appEl.innerHTML = ssr.html;
	window.__nvSsrPreHydrate = {
		rootEl: appEl.querySelector('[data-nv-id="1"]'),
		elementsByTestId: Object.fromEntries(
			Array.from(appEl.querySelectorAll("[data-testid]"), (el) => [el.dataset.testid, el])
		),
		ruleCount: ssr.rule_count,
		rootHash: ssr.root_hash_hex,
		htmlBytes: ssr.html.length,
		cssBytes: ssr.style_css.length,
	};
}
