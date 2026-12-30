// @ts-check
/**
 * What was asked of a background transfer.
 * @typedef {{
 *   transferId: string, url: string, isUpload: boolean, destPath: string | null,
 *   expectedSha256: Uint8Array | null, method?: string, timeoutMs?: number,
 * }} BackgroundPlan
 */

/**
 * The ID of a background fetch is all that the browser keeps for the next page, and exactly as long
 * as the fetch itself. So it holds the whole plan, without which nothing could be verified later.
 * @param {string | null} backgroundId
 * @param {BackgroundPlan} plan
 */
export function encodeFetchId(backgroundId, { transferId, url, isUpload, destPath, expectedSha256, method }) {
  const parts = [backgroundId, transferId, url, isUpload, destPath, expectedSha256 && [...expectedSha256]];
  if (method && method !== (isUpload ? 'POST' : 'GET')) parts.push(method);
  return JSON.stringify(parts);
}

/**
 * The plan in the ID of a background fetch, or `null` when the fetch does not belong to
 * `backgroundId`. An ID with a part missing or damaged belongs to nobody.
 * @param {string | undefined} backgroundId Omit to recognize a transfer from any session.
 * @param {string} id
 * @returns {BackgroundPlan | null}
 */
export function decodeFetchId(backgroundId, id) {
  let parts;
  try {
    parts = JSON.parse(id);
  } catch {
    return null;
  }
  if (!Array.isArray(parts) || !(parts[0] === null || typeof parts[0] === 'string')) return null;
  if (backgroundId !== undefined && parts[0] !== backgroundId) return null;
  const [, transferId, url, isUpload, destPath, digest, method] = parts;
  if (parts.length > 7 || (method !== undefined && typeof method !== 'string')) return null;
  const isDigest = Array.isArray(digest) && digest.length === 32 &&
    digest.every((byte) => Number.isInteger(byte) && byte >= 0 && byte <= 0xff);
  if (typeof transferId !== 'string' || typeof url !== 'string' || typeof isUpload !== 'boolean' ||
      !(destPath === null || typeof destPath === 'string') || !(digest === null || isDigest)) {
    return null;
  }
  return { transferId, url, isUpload, destPath, method, expectedSha256: digest && Uint8Array.from(digest) };
}

/**
 * Index by the caller's ID. Browser IDs also include the URL, method, destination and checksum,
 * so looking up just the new plan misses a conflicting start.
 * @param {import('./transfer.js').BackgroundFetchManagerLike} bg
 * @param {string | null} backgroundId
 */
export async function backgroundPlans(bg, backgroundId) {
  /** @type {Map<string, { id: string, plan: BackgroundPlan }>} */
  const plans = new Map();
  if (backgroundId !== null) {
    for (const id of await bg.getIds()) {
      const plan = decodeFetchId(backgroundId, id);
      if (plan) plans.set(plan.transferId, { id, plan });
    }
  }
  return plans;
}

/** @param {string | null} backgroundId @param {string} transferId */
export const registrationKey = (backgroundId, transferId) => 'nv-http:' + JSON.stringify([backgroundId, transferId]);
