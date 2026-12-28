// @ts-check
/** @typedef {import('../ts/biometrics_hybrid.generated.js').PasskeyRegistration} Registration */
/** @typedef {import('../ts/biometrics_hybrid.generated.js').PasskeyAssertion} Assertion */

/** @param {string} value */
function decode(value) {
  if (typeof value !== 'string' || !/^[A-Za-z0-9_-]+$/.test(value)) throw new TypeError('Invalid base64url');
  const base = value.replaceAll('-', '+').replaceAll('_', '/');
  if (base.length % 4 === 1) throw new TypeError('Invalid base64url length');
  return Uint8Array.from(atob(base + '='.repeat((4 - base.length % 4) % 4)), ch => ch.charCodeAt(0));
}

/** @param {ArrayBuffer} buffer */
function encode(buffer) {
  let binary = '';
  for (const byte of new Uint8Array(buffer)) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
}

/** WebAuthn Level 2 uses buffers where Level 3 accepts JSON.
 * @param {any} json @param {boolean} create */
function legacyOptions(json, create) {
  json.challenge = decode(json.challenge);
  if (create) json.user.id = decode(json.user.id);
  for (const descriptor of (create ? json.excludeCredentials : json.allowCredentials) ?? []) {
    descriptor.id = decode(descriptor.id);
  }
  return json;
}

/** @param {PublicKeyCredential} key */
function serialize(key) {
  if (typeof key.toJSON === 'function') return JSON.stringify(key.toJSON());
  const id = encode(key.rawId);
  const r = /** @type {AuthenticatorAssertionResponse | AuthenticatorAttestationResponse} */ (key.response);
  const data = 'signature' in r
    ? { authenticatorData: encode(r.authenticatorData), signature: encode(r.signature),
        userHandle: r.userHandle ? encode(r.userHandle) : null }
    : { attestationObject: encode(r.attestationObject), transports: r.getTransports?.() };
  return JSON.stringify({ id, rawId: id, type: key.type, authenticatorAttachment: key.authenticatorAttachment,
    clientExtensionResults: key.getClientExtensionResults(), response: { ...data, clientDataJSON: encode(r.clientDataJSON) } });
}

/** @type {import('../ts/biometrics_hybrid.generated.js').CreateBiometricsHost} */
export const createBiometricsHost = (_, rt) => {
  const api = globalThis.PublicKeyCredential;
  const credentials = globalThis.navigator?.credentials;
  const supported = !!credentials && !!api;
  /** @type {{ id: number, controller: AbortController } | undefined} */
  let active;
  const preferences = /** @type {const} */ (['required', 'preferred', 'discouraged']);
  const abort = () => {
    const current = active;
    active = undefined;
    current?.controller.abort();
  };
  /** @param {{create: true, options: Registration} | {create: false, options: Assertion}} operation @param {number} id */
  async function run(operation, id) {
    const {create, options} = operation;
    if (!supported) throw rt.fail(rt.Unsupported, 'WebAuthn unavailable');
    if (active) throw rt.fail(rt.InvalidArg, 'A ceremony is already active');
    const controller = new AbortController();
    const { signal } = controller;
    active = { id, controller };
    try {
      const json = JSON.parse(options.optionsJson);
      if (!json || typeof json !== 'object' || Array.isArray(json)) throw new TypeError('Invalid options');
      const rp = options.rpId.toLowerCase();
      const host = globalThis.location?.hostname.toLowerCase();
      if ((rp !== 'localhost' && !rp.includes('.')) || /^[0-9.]+$/.test(rp) ||
          rp.length > 253 || !rp.split('.').every(part => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(part)) ||
          (host && host !== rp && !host.endsWith('.' + rp))) throw new TypeError('Invalid relying party');
      const userVerification = preferences[options.userVerification];
      if (!userVerification) throw new TypeError('Invalid user verification');
      let result;
      if (create) {
        if (json.rp?.id && json.rp.id.toLowerCase() !== rp) throw new TypeError('Conflicting RP ID');
        json.rp = { ...json.rp, id: rp };
        const residentKey = preferences[options.residentKey];
        if (!residentKey) throw new TypeError('Invalid resident key preference');
        json.authenticatorSelection = {
          ...json.authenticatorSelection, residentKey, requireResidentKey: residentKey === 'required', userVerification,
        };
        const publicKey = api.parseCreationOptionsFromJSON?.(json) ?? legacyOptions(json, true);
        result = await credentials.create({ publicKey, signal });
      } else {
        if (json.rpId && json.rpId.toLowerCase() !== rp) throw new TypeError('Conflicting RP ID');
        json.rpId = rp;
        json.userVerification = userVerification;
        const publicKey = api.parseRequestOptionsFromJSON?.(json) ?? legacyOptions(json, false);
        result = await credentials.get({ publicKey, signal, mediation: options.conditional ? 'conditional' : 'optional' });
      }
      signal.throwIfAborted();
      if (!result) throw new DOMException('Missing credential', 'NotAllowedError');
      return serialize(/** @type {PublicKeyCredential} */ (result));
    } catch (error) {
      if (error instanceof DOMException && error.name === 'InvalidStateError') throw rt.fail(rt.InvalidArg, error.message);
      if (signal.aborted || (error instanceof DOMException && error.name === 'NotAllowedError')) throw rt.fail(rt.Cancelled, 'Ceremony cancelled');
      if (error instanceof SyntaxError || error instanceof TypeError) throw rt.fail(rt.InvalidArg, error.message);
      throw rt.fromDomError(error, rt.IoError);
    } finally {
      if (active?.controller === controller) active = undefined;
    }
  }
  return {
    probe: kind => kind === 4 && supported ? 5 : 0,
    authenticate() { throw rt.fail(rt.Unsupported, 'Use a server-verified passkey on the web'); },
    createPasskey: (options, id) => run({ create: true, options }, id),
    authenticatePasskey: (options, id) => run({ create: false, options }, id),
    isConditionalMediationAvailable: async () => {
      try { return supported && (await api?.isConditionalMediationAvailable?.() ?? false); }
      catch { return false; }
    },
    abort,
    cancel(id) { if (active?.id === id) abort(); },
    dispose: abort,
  };
};
