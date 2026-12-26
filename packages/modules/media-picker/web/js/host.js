// @ts-check
/**
 * Browser implementation of the `MediaPicker` hybrid module (`impl = "host"`).
 *
 * - Tier 1 modal zero-permission photo/video selection: `<input type="file" accept="..." multiple?>`
 * - Tier 1 zero-permission system camera sheet: `<input type="file" accept="image/*|video/*" capture="environment|user">`
 * - Tier 2 embedded picker: `[data-nv-media-picker-id="<picker_id>"]` elements take dropped files
 *   and open the file dialog on a click. `MediaPickerWebSystem` announces them with a bubbling
 *   `nvmediapicker` event; the app draws the selection.
 */

import { NvMediaPickerPolicy } from './nv_media_picker_policy.generated.js';

/** @typedef {import('../ts/media_picker_hybrid.generated.js').MediaPickerCapabilities} MediaPickerCapabilities */
/** @typedef {import('../ts/media_picker_hybrid.generated.js').MediaPickerOptions} MediaPickerOptions */
/** @typedef {import('../ts/media_picker_hybrid.generated.js').SystemCaptureOptions} SystemCaptureOptions */
/** @typedef {import('../ts/media_picker_hybrid.generated.js').EmbeddedPickerOptions} EmbeddedPickerOptions */
/** @typedef {import('../ts/media_picker_hybrid.generated.js').PickedMedia} PickedMedia */
/** @typedef {import('../ts/media_picker_hybrid.generated.js').MediaPickerProvider} MediaPickerProvider */
/** @typedef {import('../ts/media_picker_hybrid.generated.js').HybridMediaPickerEvents} Events */
/** @typedef {import('../ts/media_picker_hybrid.generated.js').CreateMediaPickerHost} CreateMediaPickerHost */
/** @typedef {import('@nativeview/host').HybridHostRuntime} Runtime */
/** @typedef {{ width: number, height: number, durationMs: bigint }} MediaSize */
/**
 * @typedef {{
 *   owner: bigint,
 *   options: EmbeddedPickerOptions,
 *   selected: PickedMedia[],
 *   element: HTMLElement | null,
 * }} Session
 */

export const MEDIA_PICKER_BIND_EVENT = 'nvmediapicker';
export const MEDIA_PICKER_ID_ATTR = 'data-nv-media-picker-id';
export const MEDIA_PICKER_INTERACTIVE_ATTR = 'data-nv-media-picker-interactive';
export const MEDIA_PICKER_RADIUS_ATTR = 'data-nv-media-picker-radius';

export const MediaKind = /** @type {const} */ ({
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

export const EmbeddedCloseReason = /** @type {const} */ ({
  Programmatic: 0,
  UserDismissed: 1,
  HostDetached: 2,
});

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
 * Whether `file` is what `filter` asks for. The file dialog filters by itself; dropped files do not.
 * @param {File} file
 * @param {number} filter
 */
export function matchesFilter(file, filter) {
  return filterToAccept(filter)
    .split(',')
    .some((accept) => file.type.startsWith(accept.slice(0, -1)));
}

/** How long a file may take to tell its size before it is handed over without one. */
const MEASURE_TIMEOUT_MS = 3000;

/**
 * Reads the size (and duration) of a picture or video. All `0` for files the browser cannot decode.
 * @param {string} uri
 * @param {boolean} isVideo
 * @returns {Promise<MediaSize>}
 */
function measure(uri, isVideo) {
  const unknown = { width: 0, height: 0, durationMs: 0n };
  if (typeof document === 'undefined') return Promise.resolve(unknown);
  return new Promise((resolve) => {
    const timer = setTimeout(() => resolve(unknown), MEASURE_TIMEOUT_MS);
    /** @param {MediaSize} size */
    const settle = (size) => {
      clearTimeout(timer);
      resolve(size);
    };
    if (isVideo) {
      const video = document.createElement('video');
      video.preload = 'metadata';
      video.onerror = () => settle(unknown);
      video.onloadedmetadata = () =>
        settle({
          width: video.videoWidth,
          height: video.videoHeight,
          durationMs: Number.isFinite(video.duration) ? BigInt(Math.round(video.duration * 1000)) : 0n,
        });
      video.src = uri;
    } else {
      const image = document.createElement('img');
      image.onerror = () => settle(unknown);
      image.onload = () => settle({ width: image.naturalWidth, height: image.naturalHeight, durationMs: 0n });
      image.src = uri;
    }
  });
}

/** @implements {MediaPickerProvider} */
class WebMediaPickerHost {
  /**
   * @param {Events} events
   * @param {Runtime} rt
   */
  constructor(events, rt) {
    this.events = events;
    this.rt = rt;
    this.nextPickerId = 1;
    this.nextAssetSeq = 1;
    /** @type {Map<number, Session>} */
    this.sessions = new Map();
    /** @type {Map<number, () => void>} */
    this.inFlight = new Map();
    this.doc = typeof document !== 'undefined' ? document : null;
    this.noSession = rt.fail(rt.NotFound, 'no such embedded media picker');

    /** @param {Event} e */
    this.onBind = (e) => this.bindElement(/** @type {HTMLElement} */ (e.target));
    /** @param {Event} e */
    this.onDragOver = (e) => {
      if (this.interactiveSession(e)) e.preventDefault();
    };
    /** @param {Event} e */
    this.onDrop = (e) => {
      const found = this.interactiveSession(e);
      if (!found) return;
      e.preventDefault();
      const files = Array.from(/** @type {DragEvent} */ (e).dataTransfer?.files ?? []);
      void this.addFiles(found.id, files.filter((file) => matchesFilter(file, found.session.options.filter)));
    };
    /** @param {Event} e */
    this.onClick = (e) => {
      const found = this.interactiveSession(e);
      // A control of the app inside the area, for example "Remove", keeps its own click.
      const control = /** @type {Element} */ (e.target).closest('a, button, input, [role="button"]');
      const area = /** @type {Element} */ (e.currentTarget);
      if (!found || (control && control !== area && area.contains(control))) return;
      const { filter, maxSelection } = found.session.options;
      this.chooseFiles({ accept: filterToAccept(filter), multiple: maxSelection !== 1 }).then(
        (files) => this.addFiles(found.id, files),
        (err) => this.events.error(found.session.owner, found.id, err.code, err.message),
      );
    };
    this.doc?.addEventListener(MEDIA_PICKER_BIND_EVENT, this.onBind, true);
  }

  /**
   * The open picker an event of a bound element belongs to, unless the app switched it off.
   * @param {Event} e
   * @returns {{ id: number, session: Session } | null}
   */
  interactiveSession(e) {
    const el = /** @type {HTMLElement} */ (e.currentTarget);
    if (el.getAttribute(MEDIA_PICKER_INTERACTIVE_ATTR) === 'false') return null;
    const id = Number(el.getAttribute(MEDIA_PICKER_ID_ATTR));
    const session = this.sessions.get(id);
    return session ? { id, session } : null;
  }

  /**
   * Opens the browser's file dialog. Resolves with no files when the user closes it.
   * @param {{ accept: string, multiple: boolean, capture?: string }} cfg
   * @param {number} [requestId]
   * @returns {Promise<File[]>}
   */
  chooseFiles(cfg, requestId = 0) {
    const doc = this.doc;
    if (!doc) return Promise.reject(this.rt.fail(this.rt.Unsupported, 'no document'));
    // Without a user gesture browsers ignore `click()` and fire no event, which would never settle.
    if (typeof navigator !== 'undefined' && navigator.userActivation?.isActive === false) {
      return Promise.reject(
        this.rt.fail(this.rt.PermissionDenied, 'media pickers must be opened from a user gesture'),
      );
    }
    return new Promise((resolve, reject) => {
      const input = doc.createElement('input');
      input.type = 'file';
      input.accept = cfg.accept;
      input.multiple = cfg.multiple;
      if (cfg.capture) input.setAttribute('capture', cfg.capture);
      input.style.display = 'none';
      const close = () => {
        this.inFlight.delete(requestId);
        input.remove();
      };
      const settle = () => {
        close();
        resolve(Array.from(input.files ?? []));
      };
      input.addEventListener('change', settle, { once: true });
      input.addEventListener('cancel', settle, { once: true });
      if (requestId) {
        this.inFlight.set(requestId, () => {
          close();
          reject(this.rt.fail(this.rt.Cancelled, 'media picker cancelled'));
        });
      }
      doc.body.appendChild(input);
      input.click();
    });
  }

  /**
   * Describes `file` without copying its bytes: the app reads them from the `blob:` URL.
   * @param {File} file
   * @returns {Promise<PickedMedia>}
   */
  async pickedMedia(file) {
    const isVideo = file.type.startsWith('video/');
    const uri = URL.createObjectURL(file);
    return {
      assetId: `web-${this.nextAssetSeq++}`,
      uriOrPath: uri,
      mimeType: file.type || 'application/octet-stream',
      kind: isVideo ? MediaKind.Video : MediaKind.Image,
      ...(await measure(uri, isVideo)),
      fileSizeBytes: BigInt(file.size),
      thumbnailUri: isVideo ? null : uri,
    };
  }

  /** @param {EmbeddedPickerOptions | MediaPickerOptions} opts */
  checkCap(opts) {
    if (opts.maxSelection > NvMediaPickerPolicy.mediaPickerMaxSelection) {
      throw this.rt.fail(this.rt.InvalidArg, 'maxSelection exceeds policy cap');
    }
  }

  /**
   * @param {bigint} surface
   * @param {number} pickerId
   * @returns {Session}
   */
  owned(surface, pickerId) {
    return this.rt.ownedSession(this.sessions, surface, pickerId, this.noSession);
  }

  /**
   * Makes `el` the drop and click area of the picker its attribute names.
   * @param {HTMLElement} el
   */
  bindElement(el) {
    const session = this.sessions.get(Number(el.getAttribute(MEDIA_PICKER_ID_ATTR)));
    for (const other of this.sessions.values()) {
      if (other.element === el && other !== session) this.unbind(other);
    }
    if (!session) return;
    el.style.borderRadius = `${el.getAttribute(MEDIA_PICKER_RADIUS_ATTR) ?? 0}px`;
    if (session.element === el) return;
    this.unbind(session);
    session.element = el;
    el.addEventListener('dragover', this.onDragOver);
    el.addEventListener('drop', this.onDrop);
    el.addEventListener('click', this.onClick);
  }

  /** @param {Session} session */
  unbind(session) {
    const el = session.element;
    session.element = null;
    el?.removeEventListener('dragover', this.onDragOver);
    el?.removeEventListener('drop', this.onDrop);
    el?.removeEventListener('click', this.onClick);
  }

  /**
   * @param {number} pickerId
   * @param {File[]} files
   */
  async addFiles(pickerId, files) {
    const open = this.sessions.get(pickerId);
    if (!open) return;
    const left = selectionCap(open.options.maxSelection) - open.selected.length;
    if (files.length === 0 || left <= 0) return;
    const items = await Promise.all(files.slice(0, left).map((file) => this.pickedMedia(file)));
    // The picker may have closed, or taken other files, while these were measured.
    const session = this.sessions.get(pickerId);
    const room = session ? selectionCap(session.options.maxSelection) - session.selected.length : 0;
    for (const item of items.splice(Math.max(0, room))) URL.revokeObjectURL(item.uriOrPath);
    if (!session || items.length === 0) return;
    session.selected.push(...items);
    this.events.selectionChanged(session.owner, pickerId, [...session.selected]);
  }

  /**
   * @param {number} pickerId
   * @param {Session} session
   * @param {0 | 1 | 2} reason
   */
  close(pickerId, session, reason) {
    this.unbind(session);
    this.sessions.delete(pickerId);
    for (const item of session.selected) URL.revokeObjectURL(item.uriOrPath);
    this.events.embeddedClosed(session.owner, pickerId, reason);
  }

  capabilities() {
    const hasDom = this.doc !== null;
    return {
      supportsPhotoPicker: hasDom,
      supportsEmbeddedPicker: hasDom,
      supportsSystemCamera: hasDom,
      supportsVideo: true,
      supportsMultiSelect: true,
      supportsOrderedSelection: false,
      reserved0: 0,
      reserved1: 0,
    };
  }

  /**
   * @param {bigint} _surface
   * @param {MediaPickerOptions} opts
   * @param {number} requestId
   */
  async pickMedia(_surface, opts, requestId) {
    this.checkCap(opts);
    const files = await this.chooseFiles(
      { accept: filterToAccept(opts.filter), multiple: opts.maxSelection !== 1 },
      requestId,
    );
    return Promise.all(files.slice(0, selectionCap(opts.maxSelection)).map((file) => this.pickedMedia(file)));
  }

  /**
   * @param {bigint} _surface
   * @param {SystemCaptureOptions} opts
   * @param {number} requestId
   */
  async captureMedia(_surface, opts, requestId) {
    const [file] = await this.chooseFiles(
      { accept: captureModeToAccept(opts.mode), multiple: false, capture: facingToCaptureAttr(opts.facing) },
      requestId,
    );
    return file ? this.pickedMedia(file) : null;
  }

  /**
   * @param {bigint} surface
   * @param {EmbeddedPickerOptions} opts
   */
  openEmbedded(surface, opts) {
    this.checkCap(opts);
    const id = this.nextPickerId++;
    this.sessions.set(id, { owner: surface, options: opts, selected: [], element: null });
    return id;
  }

  /**
   * @param {bigint} surface
   * @param {number} pickerId
   * @param {EmbeddedPickerOptions} opts
   */
  updateEmbedded(surface, pickerId, opts) {
    this.checkCap(opts);
    this.owned(surface, pickerId).options = opts;
  }

  /**
   * @param {bigint} surface
   * @param {number} pickerId
   * @param {string[]} assetIds
   */
  deselectItems(surface, pickerId, assetIds) {
    const session = this.owned(surface, pickerId);
    const [kept, removed] = [/** @type {PickedMedia[]} */ ([]), /** @type {PickedMedia[]} */ ([])];
    for (const item of session.selected) (assetIds.includes(item.assetId) ? removed : kept).push(item);
    if (removed.length === 0) return;
    session.selected = kept;
    for (const item of removed) URL.revokeObjectURL(item.uriOrPath);
    this.events.selectionChanged(session.owner, pickerId, [...kept]);
  }

  /**
   * @param {bigint} surface
   * @param {number} pickerId
   */
  closeEmbedded(surface, pickerId) {
    this.close(pickerId, this.owned(surface, pickerId), EmbeddedCloseReason.Programmatic);
  }

  /** @param {number} requestId */
  cancel(requestId) {
    this.inFlight.get(requestId)?.();
  }

  /** @param {bigint} surface */
  onSurfaceTeardown(surface) {
    if (surface === 0n) return;
    for (const [id, session] of [...this.sessions]) {
      if (session.owner === surface) this.close(id, session, EmbeddedCloseReason.HostDetached);
    }
  }

  dispose() {
    this.doc?.removeEventListener(MEDIA_PICKER_BIND_EVENT, this.onBind, true);
    for (const [id, session] of [...this.sessions]) this.close(id, session, EmbeddedCloseReason.HostDetached);
    for (const cancel of [...this.inFlight.values()]) cancel();
  }
}

/** @type {CreateMediaPickerHost} */
export const createMediaPickerHost = (events, rt) => new WebMediaPickerHost(events, rt);
