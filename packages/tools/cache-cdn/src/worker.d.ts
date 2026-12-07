export interface R2HttpMetadata {
  contentType?: string;
  contentEncoding?: string;
  contentDisposition?: string;
}

export interface R2Range {
  offset?: number;
  length?: number;
  suffix?: number;
}

export interface R2Object {
  key: string;
  size: number;
  etag: string;
  httpEtag?: string;
  uploaded: Date;
  httpMetadata?: R2HttpMetadata;
  range?: R2Range;
}

export interface R2ObjectBody extends R2Object {
  body: ReadableStream<Uint8Array> | null;
}

export interface R2Objects {
  objects: R2Object[];
  truncated: boolean;
  cursor?: string;
  delimitedPrefixes?: string[];
}

export interface R2BucketBinding {
  head(key: string): Promise<R2Object | null>;
  get(key: string, options?: { range?: Headers | R2Range }): Promise<R2ObjectBody | null>;
  list(options?: {
    limit?: number;
    prefix?: string;
    cursor?: string;
    delimiter?: string;
    startAfter?: string;
  }): Promise<R2Objects>;
}

export interface WorkerEnv {
  BUCKET: R2BucketBinding;
  BUCKET_NAME: string;
  ALLOW_VIRTUAL_HOST?: string;
}

export interface ExecutionContextLike {
  waitUntil?(promise: Promise<unknown>): void;
}

export interface EdgeCacheLike {
  match(request: Request): Promise<Response | undefined>;
  put(request: Request, response: Response): Promise<void>;
}

export function handleRequest(
  request: Request,
  env: WorkerEnv,
  ctx?: ExecutionContextLike,
  edgeCache?: EdgeCacheLike | null,
): Promise<Response>;

declare const worker: {
  fetch(request: Request, env: WorkerEnv, ctx: ExecutionContextLike): Promise<Response>;
};

export default worker;
