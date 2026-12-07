/**
 * Minimal S3 XML response builders with strict XML escaping.
 * Zero runtime dependencies; runs in Cloudflare Workers and Node 22+.
 */

const S3_XMLNS = "http://s3.amazonaws.com/doc/2006-03-01/";

/**
 * Escapes XML special characters (`& < > " '`).
 * @param {unknown} value
 * @returns {string}
 */
export function escapeXml(value) {
  const str = String(value ?? "");
  let out = "";
  let last = 0;
  for (let i = 0; i < str.length; i += 1) {
    let replacement;
    switch (str.charCodeAt(i)) {
      case 38: // &
        replacement = "&amp;";
        break;
      case 60: // <
        replacement = "&lt;";
        break;
      case 62: // >
        replacement = "&gt;";
        break;
      case 34: // "
        replacement = "&quot;";
        break;
      case 39: // '
        replacement = "&apos;";
        break;
      default:
        continue;
    }
    if (i > last) {
      out += str.slice(last, i);
    }
    out += replacement;
    last = i + 1;
  }
  return last === 0 ? str : out + str.slice(last);
}

/**
 * Encodes an S3 key/prefix/delimiter when `encoding-type=url` is requested.
 * Keeps `/` unescaped per AWS S3 URL encoding semantics.
 * @param {string} value
 * @returns {string}
 */
export function encodeS3Url(value) {
  return encodeURIComponent(String(value ?? "")).replace(/%2F/gi, "/");
}

/**
 * Formats a Date/timestamp into S3 ISO-8601 UTC format (`YYYY-MM-DDTHH:mm:ss.sssZ`).
 * @param {Date | string | number | undefined} value
 * @returns {string}
 */
export function formatIso8601(value) {
  const date = value instanceof Date ? value : new Date(value ?? 0);
  if (Number.isNaN(date.getTime())) {
    return "1970-01-01T00:00:00.000Z";
  }
  return date.toISOString();
}

/**
 * Normalizes an R2 `httpEtag` / `etag` into a quoted HTTP/S3 ETag string.
 * @param {string | undefined} rawEtag
 * @returns {string}
 */
export function formatEtag(rawEtag) {
  if (!rawEtag) {
    return '""';
  }
  const trimmed = String(rawEtag).trim();
  if (trimmed.startsWith('W/"') && trimmed.endsWith('"')) {
    return trimmed;
  }
  if (trimmed.startsWith('"') && trimmed.endsWith('"') && trimmed.length >= 2) {
    return trimmed;
  }
  const unquoted = trimmed.replace(/^"+|"+$/g, "");
  return `"${unquoted}"`;
}

/**
 * @param {string} value
 * @param {boolean} urlEncode
 * @returns {string}
 */
function encodeField(value, urlEncode) {
  return escapeXml(urlEncode ? encodeS3Url(value) : value);
}

/**
 * Renders `<Contents>` and `<CommonPrefixes>` shared between V1 and V2 list responses.
 * @param {Array<{ key: string, uploaded?: Date | string | number, httpEtag?: string, etag?: string, size?: number }>} contents
 * @param {string[]} commonPrefixes
 * @param {boolean} urlEncode
 * @returns {string}
 */
function renderContentsAndPrefixes(contents, commonPrefixes, urlEncode) {
  let xml = "";
  for (const obj of contents) {
    const key = encodeField(obj.key, urlEncode);
    const lastModified = escapeXml(formatIso8601(obj.uploaded));
    const etag = escapeXml(formatEtag(obj.httpEtag ?? obj.etag));
    const size = Number.isFinite(obj.size) ? Math.max(0, Math.trunc(obj.size)) : 0;
    xml +=
      "<Contents>" +
      `<Key>${key}</Key>` +
      `<LastModified>${lastModified}</LastModified>` +
      `<ETag>${etag}</ETag>` +
      `<Size>${size}</Size>` +
      "<StorageClass>STANDARD</StorageClass>" +
      "</Contents>";
  }
  for (const prefix of commonPrefixes) {
    xml += `<CommonPrefixes><Prefix>${encodeField(prefix, urlEncode)}</Prefix></CommonPrefixes>`;
  }
  return xml;
}

/**
 * Renders an S3 `ListObjectsV2` XML response.
 * @param {{
 *   name: string,
 *   prefix?: string,
 *   maxKeys: number,
 *   isTruncated: boolean,
 *   continuationToken?: string,
 *   nextContinuationToken?: string,
 *   startAfter?: string,
 *   delimiter?: string,
 *   encodingType?: string,
 *   contents?: Array<{ key: string, uploaded?: Date | string | number, httpEtag?: string, etag?: string, size?: number }>,
 *   commonPrefixes?: string[]
 * }} opts
 * @returns {string}
 */
export function renderListObjectsV2Xml(opts) {
  const contents = opts.contents ?? [];
  const commonPrefixes = opts.commonPrefixes ?? [];
  const urlEncode = opts.encodingType === "url";
  const keyCount = contents.length + commonPrefixes.length;

  let xml = `<?xml version="1.0" encoding="UTF-8"?>`;
  xml += `<ListBucketResult xmlns="${S3_XMLNS}">`;
  xml += `<Name>${escapeXml(opts.name)}</Name>`;
  xml += `<Prefix>${encodeField(opts.prefix ?? "", urlEncode)}</Prefix>`;
  if (opts.continuationToken) {
    xml += `<ContinuationToken>${escapeXml(opts.continuationToken)}</ContinuationToken>`;
  }
  if (opts.startAfter) {
    xml += `<StartAfter>${encodeField(opts.startAfter, urlEncode)}</StartAfter>`;
  }
  if (opts.delimiter) {
    xml += `<Delimiter>${encodeField(opts.delimiter, urlEncode)}</Delimiter>`;
  }
  xml += `<KeyCount>${keyCount}</KeyCount>`;
  xml += `<MaxKeys>${opts.maxKeys}</MaxKeys>`;
  if (urlEncode) {
    xml += "<EncodingType>url</EncodingType>";
  }
  xml += `<IsTruncated>${opts.isTruncated ? "true" : "false"}</IsTruncated>`;
  if (opts.isTruncated && opts.nextContinuationToken) {
    xml += `<NextContinuationToken>${escapeXml(opts.nextContinuationToken)}</NextContinuationToken>`;
  }
  xml += renderContentsAndPrefixes(contents, commonPrefixes, urlEncode);
  xml += "</ListBucketResult>";
  return xml;
}

/**
 * Renders an S3 `ListObjects` (V1) XML response for clients that omit `list-type=2`.
 * @param {{
 *   name: string,
 *   prefix?: string,
 *   marker?: string,
 *   nextMarker?: string,
 *   maxKeys: number,
 *   isTruncated: boolean,
 *   delimiter?: string,
 *   encodingType?: string,
 *   contents?: Array<{ key: string, uploaded?: Date | string | number, httpEtag?: string, etag?: string, size?: number }>,
 *   commonPrefixes?: string[]
 * }} opts
 * @returns {string}
 */
export function renderListObjectsV1Xml(opts) {
  const contents = opts.contents ?? [];
  const commonPrefixes = opts.commonPrefixes ?? [];
  const urlEncode = opts.encodingType === "url";

  let xml = `<?xml version="1.0" encoding="UTF-8"?>`;
  xml += `<ListBucketResult xmlns="${S3_XMLNS}">`;
  xml += `<Name>${escapeXml(opts.name)}</Name>`;
  xml += `<Prefix>${encodeField(opts.prefix ?? "", urlEncode)}</Prefix>`;
  xml += `<Marker>${encodeField(opts.marker ?? "", urlEncode)}</Marker>`;
  if (opts.delimiter) {
    xml += `<Delimiter>${encodeField(opts.delimiter, urlEncode)}</Delimiter>`;
  }
  xml += `<MaxKeys>${opts.maxKeys}</MaxKeys>`;
  if (urlEncode) {
    xml += "<EncodingType>url</EncodingType>";
  }
  xml += `<IsTruncated>${opts.isTruncated ? "true" : "false"}</IsTruncated>`;
  if (opts.isTruncated && opts.nextMarker) {
    xml += `<NextMarker>${encodeField(opts.nextMarker, urlEncode)}</NextMarker>`;
  }
  xml += renderContentsAndPrefixes(contents, commonPrefixes, urlEncode);
  xml += "</ListBucketResult>";
  return xml;
}

/**
 * Renders a standard S3 XML `<Error>` payload.
 * @param {string} code
 * @param {string} message
 * @param {string} [resource]
 * @returns {string}
 */
export function renderS3ErrorXml(code, message, resource = "") {
  return (
    '<?xml version="1.0" encoding="UTF-8"?>' +
    "<Error>" +
    `<Code>${escapeXml(code)}</Code>` +
    `<Message>${escapeXml(message)}</Message>` +
    `<Resource>${escapeXml(resource)}</Resource>` +
    "</Error>"
  );
}
