import * as _nv from '@nativeview/host';
import {
  HttpClient,
  HttpMethods,
  decodeDownloadRequestWire,
  decodeHttpRequestWire,
  decodeHttpSessionConfigWire,
  decodeResumeTransferRequestWire,
  decodeUploadRequestWire,
  encodeHttpCapabilitiesWire,
  encodeHttpResponseWire,
  encodeTransferInfoWire,
} from '../web/ts/http_hybrid.generated.ts';

/**
 * A call with a single string or byte array, and a reply of one, carries it without a length.
 *
 * Creates the `WasmServiceHandler` bridging all `HttpMethods` and push `events`
 * on a shared `WasmServiceRouter` to a live WASM `HttpClient` + `DirectWasmHost`.
 */
export function createHttpRouterHandler(
  client: HttpClient,
  host: _nv.DirectWasmHost,
  cleanup: () => void,
): _nv.WasmServiceHandler {
  return {
    invokeSync(methodId: number, request: Uint8Array): Uint8Array {
      const r = new _nv.WireReader(request);
      const w = new _nv.WireWriter();
      switch (methodId) {
        case HttpMethods.capabilities:
          r.requireEnd();
          encodeHttpCapabilitiesWire(w, client.capabilities());
          return w.toBytes();
        case HttpMethods.createSession: {
          const cfg = decodeHttpSessionConfigWire(r);
          r.requireEnd();
          w.putU64(client.createSession(cfg));
          return w.toBytes();
        }
        case HttpMethods.closeSession: {
          const sid = r.readU64();
          r.requireEnd();
          client.closeSession(sid);
          return _nv.EMPTY_BYTES;
        }
        case HttpMethods.openStream: {
          const sid = r.readU64();
          const req = decodeHttpRequestWire(r);
          const credits = r.readU32();
          r.requireEnd();
          w.putU64(client.openStream(sid, req, credits));
          return w.toBytes();
        }
        case HttpMethods.grantReadCredits: {
          const id = r.readU64();
          const add = r.readU32();
          r.requireEnd();
          client.grantReadCredits(id, add);
          return _nv.EMPTY_BYTES;
        }
        case HttpMethods.cancelStream: {
          const id = r.readU64();
          r.requireEnd();
          client.cancelStream(id);
          return _nv.EMPTY_BYTES;
        }
        case HttpMethods.sendBeacon: {
          const sid = r.readU64();
          const req = decodeHttpRequestWire(r);
          r.requireEnd();
          w.putBool(client.sendBeacon(sid, req));
          return w.toBytes();
        }
        case HttpMethods.startDownload: {
          const sid = r.readU64();
          const req = decodeDownloadRequestWire(r);
          r.requireEnd();
          return _nv.encodeUtf8Strict(client.startDownload(sid, req));
        }
        case HttpMethods.startUpload: {
          const sid = r.readU64();
          const req = decodeUploadRequestWire(r);
          r.requireEnd();
          return _nv.encodeUtf8Strict(client.startUpload(sid, req));
        }
        case HttpMethods.resumeTransfer: {
          const sid = r.readU64();
          const req = decodeResumeTransferRequestWire(r);
          r.requireEnd();
          return _nv.encodeUtf8Strict(client.resumeTransfer(sid, req));
        }
        case HttpMethods.cancelTransfer: {
          client.cancelTransfer(_nv.decodeRawStr(request));
          return _nv.EMPTY_BYTES;
        }
        case HttpMethods.listTransfers: {
          const sid = r.readU64();
          r.requireEnd();
          const list = client.listTransfers(sid);
          w.putLen(list.length);
          for (const item of list) encodeTransferInfoWire(w, item);
          return w.toBytes();
        }
        case HttpMethods.ackBackgroundSession: {
          client.ackBackgroundSession(_nv.decodeRawStr(request));
          return _nv.EMPTY_BYTES;
        }
        default:
          throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unsupported sync http method ${methodId}`);
      }
    },
    async invokeAsync(
      methodId: number,
      request: Uint8Array,
      options?: _nv.DirectCallOptions,
    ): Promise<Uint8Array> {
      const r = new _nv.WireReader(request);
      const w = new _nv.WireWriter();
      switch (methodId) {
        case HttpMethods.send: {
          const req = decodeHttpRequestWire(r);
          r.requireEnd();
          encodeHttpResponseWire(w, await client.send(req, options));
          return w.toBytes();
        }
        case HttpMethods.sendWithSession: {
          const sid = r.readU64();
          const req = decodeHttpRequestWire(r);
          r.requireEnd();
          encodeHttpResponseWire(w, await client.sendWithSession(sid, req, options));
          return w.toBytes();
        }
        case HttpMethods.writeStreamChunk: {
          const id = r.readU64();
          const data = r.readBytes();
          const eof = r.readBool();
          r.requireEnd();
          await client.writeStreamChunk(id, data, eof, options);
          return _nv.EMPTY_BYTES;
        }
        case HttpMethods.pauseTransfer: {
          return _nv.encodeOptRawBytes(await client.pauseTransfer(_nv.decodeRawStr(request), options));
        }
        default:
          throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unsupported async http method ${methodId}`);
      }
    },
    events(signal?: AbortSignal) {
      return host.events(HttpClient.SERVICE_ID, signal);
    },
    dispose() {
      cleanup();
      client.dispose();
    },
  };
}
