import * as _nv from '@nativeview/host';
import {
  ApplyMode,
  InstallOrigin,
  PayloadFormat,
  UpdateKind,
  UpdatePhase,
  UpdaterClient,
  type ActiveSlotInfo,
  type UpdateCheckOptions,
  type UpdateInfo,
  type UpdateProgress,
  type UpdateStateEvent,
} from '../../web/ts/updater_hybrid.generated.ts';
import {
  createUpdaterWebHost,
  NV_SKIP_WAITING_MESSAGE,
  WebUpdaterHost,
  type SwManifest,
  type WebUpdateResult,
  type WebUpdaterOptions,
} from '../../web/js/host.js';

export * from '../../web/ts/updater_hybrid.generated.ts';
export {
  createUpdaterWebHost,
  NV_SKIP_WAITING_MESSAGE,
  WebUpdaterHost,
  type SwManifest,
  type WebUpdateResult,
  type WebUpdaterOptions,
};

export interface UpdaterSubscriptions {
  onProgress?: (progress: UpdateProgress) => void;
  onStateChange?: (event: UpdateStateEvent) => void;
  onRolledBack?: (slot: ActiveSlotInfo, reason: string) => void;
}

const WEB_UPDATE_ID_PREFIX = 'web-sw:';

/**
 * Ergonomic async + event wrapper over generated `UpdaterClient` and optional PWA Service Worker
 * host (`WebUpdaterHost`).
 */
export class UpdaterManager {
  readonly client: UpdaterClient;
  readonly webHost: WebUpdaterHost | null;
  private readonly controllers = new Set<AbortController>();
  private readonly webCandidates = new Map<string, { info: UpdateInfo; result: WebUpdateResult }>();

  constructor(client: UpdaterClient = new UpdaterClient(), webOptions?: WebUpdaterOptions) {
    this.client = client;
    this.webHost = webOptions ? createUpdaterWebHost(webOptions) : null;
  }

  /** Subscribes to updater progress, state transitions, and rollback notifications. */
  subscribe(handlers: UpdaterSubscriptions): () => void {
    const ctrl = new AbortController();
    this.controllers.add(ctrl);
    const pump = <T>(iter: AsyncIterable<T>, fn: (item: T) => void): void => {
      void (async () => {
        try {
          for await (const item of iter) {
            if (ctrl.signal.aborted) break;
            fn(item);
          }
        } catch {
          // Subscription closed or aborted.
        }
      })();
    };
    if (handlers.onProgress) {
      pump(this.client.updateProgress(ctrl.signal), (ev) => handlers.onProgress?.(ev.progress));
    }
    if (handlers.onStateChange) {
      pump(this.client.updateStateChanged(ctrl.signal), (ev) => handlers.onStateChange?.(ev.event));
    }
    if (handlers.onRolledBack) {
      pump(this.client.slotRolledBack(ctrl.signal), (ev) => handlers.onRolledBack?.(ev.slot, ev.reason));
    }
    return () => {
      this.controllers.delete(ctrl);
      ctrl.abort();
    };
  }

  currentState(): UpdateStateEvent {
    return this.client.currentState();
  }

  async check(options: Partial<UpdateCheckOptions> = {}): Promise<UpdateInfo | null> {
    if (this.webHost) {
      const webRes = await this.webHost.check();
      if (webRes.available) {
        const version = webRes.version ?? '0.0.0';
        const suffix = webRes.revision ?? webRes.kind;
        const updateId = `${WEB_UPDATE_ID_PREFIX}${version}:${suffix}`;
        const m = webRes.manifest ?? null;
        const info: UpdateInfo = {
          updateId,
          kind: UpdateKind.WebServiceWorker,
          version,
          sequence: 0n,
          releaseNotes: null,
          publishedAtUnixS: null,
          downloadSizeBytes: 0n,
          deltaSizeBytes: null,
          mandatory: false,
          sha256Hex: m?.assets_hash ?? m?.wasm_hash ?? m?.sw_hash ?? '',
          downloadUrl: this.webHost.manifestUrl,
          deltaUrl: null,
          deltaSha256Hex: null,
          signature: null,
          deltaSignature: null,
          assetsUrl: m?.assets_manifest_url ?? null,
          assetsSha256Hex: m?.assets_hash ?? null,
          providerId: webRes.assetsOnly ? 'web-assets' : 'web-service-worker',
          format: PayloadFormat.Unknown,
        };
        this.webCandidates.set(updateId, { info, result: webRes });
        return info;
      }
    }
    return this.client.check({
      channel: options.channel ?? null,
      force: options.force ?? false,
      includeOta: options.includeOta ?? true,
      includeNative: options.includeNative ?? true,
      allowPrerelease: options.allowPrerelease ?? false,
    });
  }

  download(updateId: string): Promise<string> {
    if (this.webCandidates.has(updateId)) {
      return Promise.resolve(updateId);
    }
    return this.client.download(updateId);
  }

  cancelDownload(updateId: string): void {
    if (this.webCandidates.has(updateId)) return;
    this.client.cancelDownload(updateId);
  }

  async apply(updateId: string, mode: ApplyMode = ApplyMode.OnNextRestart): Promise<UpdateStateEvent> {
    const webCandidate = this.webCandidates.get(updateId);
    if (this.webHost && (webCandidate !== undefined || updateId.startsWith(WEB_UPDATE_ID_PREFIX))) {
      const activeSlot: ActiveSlotInfo = {
        slotName: 'web',
        version: webCandidate?.info.version ?? this.webHost.currentManifest?.version ?? '0.0.0',
        sequence: 0n,
        healthy: true,
        bootAttempts: 0,
        pendingSlot: null,
        nativeVersion: 'web',
      };
      if (webCandidate?.result.assetsOnly) {
        this.webCandidates.delete(updateId);
        return {
          phase: UpdatePhase.UpToDate,
          origin: InstallOrigin.WebPwa,
          activeSlot,
          available: webCandidate.info,
          errorMessage: null,
        };
      }
      if (mode === ApplyMode.OnNextRestart) {
        return {
          phase: UpdatePhase.RestartRequired,
          origin: InstallOrigin.WebPwa,
          activeSlot,
          available: webCandidate?.info ?? null,
          errorMessage: null,
        };
      }
      const res = await this.webHost.apply();
      if (res.applied) this.webCandidates.delete(updateId);
      return {
        phase: res.applied ? UpdatePhase.Applying : UpdatePhase.Failed,
        origin: InstallOrigin.WebPwa,
        activeSlot,
        available: webCandidate?.info ?? null,
        errorMessage: res.applied ? null : 'no waiting Service Worker to activate',
      };
    }
    return this.client.apply(updateId, mode);
  }

  markHealthy(): ActiveSlotInfo {
    return this.client.markHealthy();
  }

  rollback(reason: string | null = null): ActiveSlotInfo {
    return this.client.rollback(reason);
  }

  dispose(): void {
    for (const ctrl of this.controllers) ctrl.abort();
    this.controllers.clear();
    this.webCandidates.clear();
    this.webHost?.dispose();
    this.client.dispose();
  }
}

function tryAutoLoadUpdaterSync(): void {
  _nv.tryAutoLoadNativeModule('nativeview_updater', {
    envVar: 'NV_UPDATER_LIB',
    moduleUrl: import.meta.url,
    reregisterSymbol: 'nv_mod_updater_reregister_runtime',
    unregisterSymbol: 'nv_mod_updater_unregister_runtime',
  });
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(
  UpdaterClient.SERVICE_ID,
  tryAutoLoadUpdaterSync,
);
