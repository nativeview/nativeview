// @ts-check
/**
 * Browser implementation of the `MediaPicker` hybrid module (`impl = "host"`, `0x0022`).
 *
 * - Tier 1 modal zero-permission photo/video selection: `<input type="file" accept="..." multiple?>`
 * - Tier 1 zero-permission system camera sheet: `<input type="file" accept="image/*|video/*" capture="environment|user">`
 * - Tier 2 embedded inline picker fallback: interactive drag-and-drop + click-to-add thumbnail
 *   grid mounted inside `[data-nv-media-picker-id="<picker_id>"]` containers when `nvmediapicker`
 *   fires, with continuous selection/deselection and multi-surface isolation.
 */

import { NvMediaPickerPolicy } from './nv_media_picker_policy.generated.js';

export const MEDIA_PICKER_BIND_EVENT = 'nvmediapicker';
export const MEDIA_PICKER_ID_ATTR = 'data-nv-media-picker-id';
export const MEDIA_PICKER_INTERACTIVE_ATTR = 'data-nv-media-picker-interactive';
export const MEDIA_PICKER_RADIUS_ATTR = 'data-nv-media-picker-radius';


/** @enum {number} */
export const MediaKind = Object.freeze({
  Image: 1,
  Video: 2,
  LivePhoto: 3,
});

/** @enum {number} */
export const MediaFilter = Object.freeze({
  Images: 1,
  Videos: 2,
  ImagesAndVideos: 3,
  LivePhotos: 4,
});

/** @enum {number} */
export const MediaCaptureMode = Object.freeze({
  Photo: 1,
  Video: 2,
});

/** @enum {number} */
export const MediaCameraFacing = Object.freeze({
  Unspecified: 0,
  Back: 1,
  Front: 2,
});

/** @enum {number} */
export const EmbeddedCloseReason = Object.freeze({
  Programmatic: 0,
  UserDismissed: 1,
  HostDetached: 2,
});

/**
 * @param {number} code
 * @param {string} message
 */
function modError(code, message) {
  const err = new Error(message);
  /** @type {any} */ (err).code = code;
  return err;
}

/**
 * The effective selection cap: `maxSelection`, or the policy cap for `0` ("up to the policy cap").
 * @param {number} maxSelection
 */
export function selectionCap(maxSelection) {
  return maxSelection > 0 ? maxSelection : NvMediaPickerPolicy.mediaPickerMaxSelection;
}

/** @param {number} filter */
export function filterToAccept(filter) {
  switch (filter) {
    case MediaFilter.Images:
    case MediaFilter.LivePhotos:
      return 'image/*';
    case MediaFilter.Videos:
      return 'video/*';
    case MediaFilter.ImagesAndVideos:
    default:
      return 'image/*,video/*';
  }
}

/** @param {number} mode */
export function captureModeToAccept(mode) {
  return mode === MediaCaptureMode.Video ? 'video/*' : 'image/*';
}

/** @param {number} facing */
export function facingToCaptureAttr(facing) {
  if (facing === MediaCameraFacing.Front) return 'user';
  return 'environment';
}

/**
 * Converts a browser `File` into a `PickedMedia` payload without copying raw bytes over FFI.
 * @param {File} file
 * @param {string} assetId
 * @param {{ createObjectURL?: (obj: Blob) => string }} urlApi
 */
export function fileToPickedMedia(file, assetId, urlApi) {
  const mime = file.type || 'application/octet-stream';
  const isVideo = mime.startsWith('video/');
  const uri = typeof urlApi?.createObjectURL === 'function' ? urlApi.createObjectURL(file) : `file://${file.name}`;
  return {
    asset_id: assetId,
    uri_or_path: uri,
    mime_type: mime,
    kind: isVideo ? MediaKind.Video : MediaKind.Image,
    width: 0,
    height: 0,
    duration_ms: 0,
    file_size_bytes: typeof file.size === 'number' ? file.size : 0,
    thumbnail_uri: isVideo ? null : uri,
  };
}

/**
 * Creates a multi-surface isolated browser `MediaPicker` host.
 *
 * @param {{
 *   doc?: Document,
 *   urlApi?: { createObjectURL?: (obj: Blob) => string, revokeObjectURL?: (u: string) => void },
 *   onSelectionChanged?: (surface: bigint, pickerId: number, items: any[]) => void,
 *   onEmbeddedClosed?: (surface: bigint, pickerId: number, reason: number) => void,
 *   onError?: (surface: bigint, pickerId: number, code: number, message: string) => void,
 * }} [env]
 */
export function createMediaPickerHost(env = {}) {
  const doc = env.doc ?? (typeof document !== 'undefined' ? document : null);
  const urlApi = env.urlApi ?? (typeof URL !== 'undefined' ? URL : {});
  let nextPickerId = 1;
  let nextAssetSeq = 1;

  /**
   * @type {Map<number, {
   *   surface: bigint,
   *   options: any,
   *   selected: any[],
   *   element: HTMLElement | null,
   *   objectUrls: string[],
   * }>}
   */
  const sessions = new Map();

  function revokeSessionUrls(session) {
    if (typeof urlApi?.revokeObjectURL === 'function') {
      for (const u of session.objectUrls) {
        try {
          urlApi.revokeObjectURL(u);
        } catch {
          // Ignore already-revoked blob URLs.
        }
      }
    }
    session.objectUrls = [];
  }

  /**
   * Launches a transient `<input type="file">` picker and resolves with chosen `File[]`.
   * @param {{ accept: string, multiple: boolean, capture?: string }} cfg
   * @returns {Promise<File[]>}
   */
  function launchFileInput(cfg) {
    if (!doc || typeof doc.createElement !== 'function') {
      return Promise.reject(modError(4 /* Unsupported */, 'DOM document unavailable'));
    }
    return new Promise((resolve) => {
      const input = doc.createElement('input');
      input.type = 'file';
      input.accept = cfg.accept;
      input.multiple = Boolean(cfg.multiple);
      if (cfg.capture) {
        input.setAttribute('capture', cfg.capture);
      }
      input.style.display = 'none';
      let settled = false;
      const finish = (files) => {
        if (settled) return;
        settled = true;
        if (input.parentNode) {
          input.parentNode.removeChild(input);
        }
        resolve(files);
      };
      input.addEventListener('change', () => {
        const list = input.files ? Array.from(input.files) : [];
        finish(list);
      });
      input.addEventListener('cancel', () => finish([]));
      if (doc.body && typeof doc.body.appendChild === 'function') {
        doc.body.appendChild(input);
      }
      input.click();
    });
  }

  /**
   * Renders the inline dropzone / selected-items grid into a bound container element.
   * @param {number} pickerId
   * @param {any} session
   */
  function renderDropzone(pickerId, session) {
    const el = session.element;
    if (!el || !doc) return;
    const radius = el.getAttribute(MEDIA_PICKER_RADIUS_ATTR) || '16';
    el.style.borderRadius = `${radius}px`;
    el.style.overflow = 'hidden';
    el.setAttribute('data-nv-media-picker-count', String(session.selected.length));
  }

  /**
   * Binds a DOM container element (`[data-nv-media-picker-id]`) to its open embedded session.
   * @param {HTMLElement} el
   */
  function bindElement(el) {
    const rawId = el.getAttribute(MEDIA_PICKER_ID_ATTR);
    const pickerId = rawId ? Number.parseInt(rawId, 10) : 0;
    if (!pickerId || !sessions.has(pickerId)) return false;
    const session = sessions.get(pickerId);
    if (!session) return false;
    session.element = el;
    if (typeof el.addEventListener === 'function' && !el.getAttribute('data-nv-mp-bound')) {
      el.setAttribute('data-nv-mp-bound', '1');
      el.addEventListener('dragover', (ev) => {
        if (typeof ev?.preventDefault === 'function') ev.preventDefault();
      });
      el.addEventListener('drop', (ev) => {
        if (typeof ev?.preventDefault === 'function') ev.preventDefault();
        const files = ev?.dataTransfer?.files ? Array.from(ev.dataTransfer.files) : [];
        if (files.length > 0) addFilesToEmbedded(session.surface, pickerId, files);
      });
      el.addEventListener('click', () => {
        if (el.getAttribute(MEDIA_PICKER_INTERACTIVE_ATTR) === 'false') return;
        void launchFileInput({
          accept: filterToAccept(session.options.filter),
          multiple: session.options.max_selection !== 1,
        }).then((files) => {
          if (files.length > 0 && sessions.has(pickerId)) {
            addFilesToEmbedded(session.surface, pickerId, files);
          }
        });
      });
    }
    renderDropzone(pickerId, session);
    return true;
  }

  /**
   * Adds `File[]` to an open embedded picker session (e.g. from drag-and-drop or dropzone click)
   * and fires `onSelectionChanged`.
   * @param {bigint} surface
   * @param {number} pickerId
   * @param {File[]} files
   */
  function addFilesToEmbedded(surface, pickerId, files) {
    const session = sessions.get(pickerId);
    if (!session || session.surface !== surface) {
      throw modError(5 /* NotFound */, 'embedded picker session not found');
    }
    const cap = selectionCap(session.options.max_selection);
    for (const file of files) {
      if (session.selected.length >= cap) break;
      const assetId = `web-${pickerId}-${nextAssetSeq++}`;
      const picked = fileToPickedMedia(file, assetId, urlApi);
      if (picked.uri_or_path.startsWith('blob:')) {
        session.objectUrls.push(picked.uri_or_path);
      }
      session.selected.push(picked);
    }
    renderDropzone(pickerId, session);
    env.onSelectionChanged?.(surface, pickerId, session.selected.slice());
    return session.selected.slice();
  }

  return {
    capabilities(_surface) {
      const hasDom = Boolean(doc && typeof doc.createElement === 'function');
      return {
        supports_photo_picker: hasDom,
        supports_embedded_picker: hasDom,
        supports_system_camera: hasDom,
        supports_video: true,
        supports_multi_select: true,
        supports_ordered_selection: false,
        reserved0: 0,
        reserved1: 0,
      };
    },

    async pickMedia(_surface, opts) {
      if (opts.max_selection > NvMediaPickerPolicy.mediaPickerMaxSelection) {
        throw modError(2 /* InvalidArg */, 'max_selection exceeds policy cap');
      }
      const files = await launchFileInput({
        accept: filterToAccept(opts.filter),
        multiple: opts.max_selection !== 1,
      });
      const limit = selectionCap(opts.max_selection);
      return files.slice(0, limit).map((f) => fileToPickedMedia(f, `web-pick-${nextAssetSeq++}`, urlApi));
    },

    async captureMedia(_surface, opts) {
      const files = await launchFileInput({
        accept: captureModeToAccept(opts.mode),
        multiple: false,
        capture: facingToCaptureAttr(opts.facing),
      });
      if (files.length === 0) return null;
      return fileToPickedMedia(files[0], `web-cap-${nextAssetSeq++}`, urlApi);
    },

    openEmbedded(surface, opts) {
      if (opts.max_selection > NvMediaPickerPolicy.mediaPickerMaxSelection) {
        throw modError(2 /* InvalidArg */, 'max_selection exceeds policy cap');
      }
      const id = nextPickerId++;
      sessions.set(id, {
        surface,
        options: { ...opts },
        selected: [],
        element: null,
        objectUrls: [],
      });
      return id;
    },

    updateEmbedded(surface, pickerId, opts) {
      if (pickerId === 0 || opts.max_selection > NvMediaPickerPolicy.mediaPickerMaxSelection) {
        throw modError(2 /* InvalidArg */, 'invalid update_embedded args');
      }
      const session = sessions.get(pickerId);
      if (!session || session.surface !== surface) {
        throw modError(5 /* NotFound */, 'embedded picker session not found');
      }
      session.options = { ...opts };
      renderDropzone(pickerId, session);
    },

    deselectItems(surface, pickerId, assetIds) {
      if (pickerId === 0 || !Array.isArray(assetIds) || assetIds.length === 0) {
        throw modError(2 /* InvalidArg */, 'invalid deselect_items args');
      }
      const session = sessions.get(pickerId);
      if (!session || session.surface !== surface) {
        throw modError(5 /* NotFound */, 'embedded picker session not found');
      }
      const removeSet = new Set(assetIds);
      const removed = session.selected.filter((item) => removeSet.has(item.asset_id));
      for (const item of removed) {
        if (item.uri_or_path.startsWith('blob:')) {
          if (typeof urlApi?.revokeObjectURL === 'function') {
            try {
              urlApi.revokeObjectURL(item.uri_or_path);
            } catch {
              // Ignore already-revoked blob URLs.
            }
          }
          session.objectUrls = session.objectUrls.filter((u) => u !== item.uri_or_path);
        }
      }
      session.selected = session.selected.filter((item) => !removeSet.has(item.asset_id));
      renderDropzone(pickerId, session);
      env.onSelectionChanged?.(surface, pickerId, session.selected.slice());
    },

    onSurfaceTeardown(surface) {
      for (const [id, session] of Array.from(sessions.entries())) {
        if (session.surface !== surface) continue;
        revokeSessionUrls(session);
        sessions.delete(id);
        env.onEmbeddedClosed?.(surface, id, EmbeddedCloseReason.HostDetached);
      }
    },

    closeEmbedded(surface, pickerId) {
      if (pickerId === 0) {
        throw modError(2 /* InvalidArg */, 'invalid picker_id');
      }
      const session = sessions.get(pickerId);
      if (!session || session.surface !== surface) {
        throw modError(5 /* NotFound */, 'embedded picker session not found');
      }
      revokeSessionUrls(session);
      sessions.delete(pickerId);
      env.onEmbeddedClosed?.(surface, pickerId, EmbeddedCloseReason.Programmatic);
    },

    bindElement,
    addFilesToEmbedded,
  };
}
