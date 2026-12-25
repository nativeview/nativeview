import * as _nv from '@nativeview/host';
import {
  ApplyMode,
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
  type WebUpdaterOptions,
} from '../../web/js/host.js';

export * from '../../web/ts/updater_hybrid.generated.ts';
export {
  createUpdaterWebHost,
  NV_SKIP_WAITING_MESSAGE,
  WebUpdaterHost,
  type SwManifest,
  type WebUpdaterOptions,
};

export interface UpdaterSubscriptions {
  onProgress?: (progress: UpdateProgress) => void;
  onStateChange?: (event: UpdateStateEvent) => void;
  onRolledBack?: (slot: ActiveSlotInfo, reason: string) => void;
}

/**
 * Ergonomic async + event wrapper over generated `UpdaterClient` and optional PWA Service Worker
 * host (`WebUpdaterHost`).
 */
export class UpdaterManager {
  readonly client: UpdaterClient;
  readonly webHost: WebUpdaterHost | null;
  private readonly controllers = new Set<AbortController>();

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
    if (this.webHost) await this.webHost.checkForUpdate();
    return this.client.check({
      channel: options.channel ?? null,
      force: options.force ?? false,
      includeOta: options.includeOta ?? true,
      includeNative: options.includeNative ?? true,
      allowPrerelease: options.allowPrerelease ?? false,
    });
  }

  download(updateId: string): Promise<string> {
    return this.client.download(updateId);
  }

  cancelDownload(updateId: string): void {
    this.client.cancelDownload(updateId);
  }

  apply(updateId: string, mode: ApplyMode = ApplyMode.OnNextRestart): Promise<UpdateStateEvent> {
    if (this.webHost && mode === ApplyMode.Immediate) {
      this.webHost.applyUpdate();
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
