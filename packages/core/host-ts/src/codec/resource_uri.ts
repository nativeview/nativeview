/**
 * Which URI and asset strings a host may load (Rust `nativeview_codec::resource_uri_allowed`; the
 * shared flat record vectors prove both equal).
 */

/**
 * Whether the valid UTF-8 `b[start .. end)` is a URI or asset path that cannot run script or escape
 * a CSS string: not blank, no control characters, `)`, quotes, `\` or `</`, no Unicode white space
 * in front of the scheme, and not `javascript:`, `vbscript:`, `data:text/html` or
 * `data:application/xhtml`.
 */
export function resourceUriAllowed(b: Uint8Array, start: number, end: number): boolean {
  for (let i = start; i < end; i++) {
    const c = b[i]!;
    if (c < 0x20 || c === 0x7f || c === 0x29 || c === 0x22 || c === 0x27 || c === 0x5c) return false;
    if (c === 0x3c && i + 1 < end && b[i + 1] === 0x2f) return false;
  }
  const at = skipSpaces(b, start, end);
  if (at === end || startsWithUnicodeSpace(b, at, end)) return false;
  if (startsWith(b, at, end, 'javascript:') || startsWith(b, at, end, 'vbscript:')) return false;
  if (!startsWith(b, at, end, 'data:')) return true;
  const mime = skipSpaces(b, at + 5, end);
  return !startsWith(b, mime, end, 'text/html') && !startsWith(b, mime, end, 'application/xhtml');
}

function skipSpaces(b: Uint8Array, at: number, end: number): number {
  let i = at;
  while (i < end && b[i] === 0x20) i++;
  return i;
}

/** ASCII case-insensitive; `prefix` is lower case. */
function startsWith(b: Uint8Array, at: number, end: number, prefix: string): boolean {
  if (end - at < prefix.length) return false;
  for (let i = 0; i < prefix.length; i++) {
    const c = b[at + i]!;
    if ((c >= 0x41 && c <= 0x5a ? c + 0x20 : c) !== prefix.charCodeAt(i)) return false;
  }
  return true;
}

/** U+FEFF or non-ASCII white space, which other parsers strip before they look at the scheme. */
function startsWithUnicodeSpace(b: Uint8Array, at: number, end: number): boolean {
  const b1 = at + 1 < end ? b[at + 1]! : 0;
  const b2 = at + 2 < end ? b[at + 2]! : 0;
  switch (b[at]) {
    case 0xc2:
      return b1 === 0x85 || b1 === 0xa0;
    case 0xe1:
      return b1 === 0x9a && b2 === 0x80;
    case 0xe2:
      return (
        (b1 === 0x80 && ((b2 >= 0x80 && b2 <= 0x8a) || b2 === 0xa8 || b2 === 0xa9 || b2 === 0xaf)) ||
        (b1 === 0x81 && b2 === 0x9f)
      );
    case 0xe3:
      return b1 === 0x80 && b2 === 0x80;
    case 0xef:
      return b1 === 0xbb && b2 === 0xbf;
    default:
      return false;
  }
}
