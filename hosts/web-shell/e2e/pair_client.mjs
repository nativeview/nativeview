/**
 * Live `nv pair` binary WebSocket / WebTransport thin-client harness loaded lazily by
 * `hosts/web-shell/index.html` only when `?pair=` is set.
 */

function hexToUint8Array(hex) {
	const clean = (hex || "").replace(/[^0-9a-fA-F]/g, "");
	if (clean.length !== 64) return null;
	const out = new Uint8Array(32);
	for (let i = 0; i < 32; i++) {
		out[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16);
	}
	return out;
}

function parsePairTarget(rawPair, explicitToken) {
	const pageParams = new URLSearchParams(window.location.search);
	const explicitCertHash = (pageParams.get("cert_hash") || "").trim();
	const explicitWtUrl = (pageParams.get("wt") || "").trim();
	if (/^nv:\/\/pair/i.test(rawPair)) {
		const parsed = new URL(rawPair.replace(/^nv:\/\//i, "http://"));
		const host = (parsed.searchParams.get("host") || window.location.hostname || "127.0.0.1").trim();
		const wsPort = (parsed.searchParams.get("wss") || parsed.searchParams.get("ws") || "").trim();
		const quicPort = (parsed.searchParams.get("quic") || parsed.searchParams.get("udp") || "").trim();
		const uriToken = (parsed.searchParams.get("token") || "").trim();
		const certHash = (parsed.searchParams.get("cert_hash") || explicitCertHash).trim();
		if (!wsPort && !quicPort) {
			throw new Error("nv://pair URI is missing quic=<port> or wss=<port> parameter.");
		}
		const proto = window.location.protocol === "https:" ? "wss://" : "ws://";
		const hostPart = host.includes(":") && !host.startsWith("[") ? `[${host}]` : host;
		return {
			wsUrl: wsPort ? `${proto}${hostPart}:${wsPort}/nativeview-wire` : "",
			wtUrl: quicPort ? `https://${hostPart}:${quicPort}/nativeview-wire` : explicitWtUrl,
			certHash,
			token: explicitToken || uriToken,
		};
	}
	const wsUrl = /^wss?:\/\//i.test(rawPair)
		? rawPair
		: `${window.location.protocol === "https:" ? "wss://" : "ws://"}${rawPair}`;
	return { wsUrl, wtUrl: explicitWtUrl, certHash: explicitCertHash, token: explicitToken };
}

function setPairConnectionAttrs(appEl, statusEl, state, connected, extra = {}) {
	if (statusEl) {
		statusEl.dataset.mode = "paired";
		statusEl.dataset.pairState = state;
		statusEl.dataset.pairConnected = String(Boolean(connected));
		if (extra.url !== undefined) statusEl.dataset.pairUrl = extra.url;
		if (extra.sessionId !== undefined) statusEl.dataset.pairSessionId = String(extra.sessionId);
		if (extra.frames !== undefined) statusEl.dataset.pairFrames = String(extra.frames);
	}
	if (appEl) {
		appEl.dataset.nvMode = "paired";
		appEl.dataset.pairState = state;
		appEl.dataset.pairConnected = String(Boolean(connected));
		if (extra.frames !== undefined) appEl.dataset.pairFrames = String(extra.frames);
	}
}

async function tryWebTransportConnect(host, wtUrl, certHashHex) {
	if (typeof window.WebTransport !== "function" || !wtUrl) return null;
	const hashBytes = hexToUint8Array(certHashHex);
	const opts = hashBytes
		? { serverCertificateHashes: [{ algorithm: "sha-256", value: hashBytes }] }
		: {};
	const transport = new window.WebTransport(wtUrl, opts);
	await Promise.race([
		transport.ready,
		new Promise((_, reject) => setTimeout(() => reject(new Error("WebTransport timeout")), 400)),
	]);
	const bi = await transport.createBidirectionalStream();
	const writer = bi.writable.getWriter();
	const reader = bi.readable.getReader();
	await writer.write(host.build_pair_hello());
	return { transport, writer, reader };
}

export function bootPairedClient({ wasmMod, rawPairUrl, explicitToken, appEl, statusEl }) {
	const { wsUrl, wtUrl, certHash, token } = parsePairTarget(rawPairUrl, explicitToken);
	if (!token) {
		throw new Error("Missing ?token=<pairing_token> query parameter for ?pair= live pairing mode.");
	}
	const targetLabel = wtUrl || wsUrl;
	setPairConnectionAttrs(appEl, statusEl, "connecting", false, { url: targetLabel, sessionId: 0, frames: 0 });
	if (statusEl) {
		statusEl.textContent = "Pair: connecting…";
		statusEl.dataset.state = "connecting";
	}
	const host = wasmMod.NvWebHost.create_paired("app", token);
	window.__nvPairHost = host;
	if (wtUrl && certHash && typeof window.WebTransport === "function" && !wsUrl) {
		tryWebTransportConnect(host, wtUrl, certHash).catch((err) => {
			console.warn("[NV Pair] WebTransport connect failed:", err);
		});
		return host;
	}
	const ws = new WebSocket(wsUrl);
	ws.binaryType = "arraybuffer";
	host.attach_pair_socket(ws);

	const sendBinary = (bytes) => {
		if (bytes && bytes.length > 0 && ws.readyState === WebSocket.OPEN) {
			ws.send(bytes);
		}
	};

	ws.addEventListener("open", () => {
		setPairConnectionAttrs(appEl, statusEl, "authenticating", false, {
			url: wsUrl,
			sessionId: host.session_id(),
			frames: host.frames_received(),
		});
		if (statusEl) {
			statusEl.textContent = "Pair: authenticating…";
			statusEl.dataset.state = "connecting";
		}
		sendBinary(host.build_pair_hello());
	});

	ws.addEventListener("message", (ev) => {
		if (!(ev.data instanceof ArrayBuffer)) {
			return;
		}
		try {
			const reply = host.on_pair_binary_message(new Uint8Array(ev.data));
			sendBinary(reply);
			let extra;
			while ((extra = host.take_outbound_message()) && extra.length > 0) {
				sendBinary(extra);
			}
			const connected = host.is_connected();
			setPairConnectionAttrs(appEl, statusEl, connected ? "connected" : "authenticating", connected, {
				url: wsUrl,
				sessionId: host.session_id(),
				frames: host.frames_received(),
			});
		} catch (err) {
			console.error("[NV Pair] Binary frame error:", err);
			setPairConnectionAttrs(appEl, statusEl, "error", false, {
				url: wsUrl,
				sessionId: host.session_id(),
				frames: host.frames_received(),
			});
			if (statusEl) {
				statusEl.textContent = `Pair error: ${err}`;
				statusEl.dataset.state = "offline";
			}
		}
	});

	ws.addEventListener("error", () => {
		setPairConnectionAttrs(appEl, statusEl, "error", false, {
			url: wsUrl,
			sessionId: host.session_id(),
			frames: host.frames_received(),
		});
		if (statusEl) {
			statusEl.textContent = "Pair: socket error";
			statusEl.dataset.state = "offline";
		}
	});

	ws.addEventListener("close", () => {
		setPairConnectionAttrs(appEl, statusEl, "disconnected", false, {
			url: wsUrl,
			sessionId: host.session_id(),
			frames: host.frames_received(),
		});
		if (statusEl) {
			statusEl.textContent = "Pair: disconnected";
			statusEl.dataset.state = "offline";
		}
	});

	window.addEventListener(
		"pagehide",
		() => {
			try {
				host.disconnect();
			} catch {}
		},
		{ once: true }
	);

	window.__nvPairHost = host;
	window.__nvPairSocket = ws;
	return host;
}
