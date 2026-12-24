// Minimal ambient types for the `node:test` / `node:assert/strict` / `node:*` surface the suites
// use, so `tsc --noEmit` type-checks the tests without installing `@types/node` (zero dependencies).
declare const process: {
  readonly env: Record<string, string | undefined>;
  readonly pid?: number;
  readonly platform?: string;
};

declare module 'node:test' {
  export interface TestContext {
    skip(message?: string): void;
  }
  export function test(
    name: string,
    fn: (t: TestContext) => void | Promise<void>,
  ): Promise<void>;
  export function test(
    name: string,
    options: { skip?: boolean | string; timeout?: number },
    fn: (t: TestContext) => void | Promise<void>,
  ): Promise<void>;
  export default test;
}

declare module 'node:assert/strict' {
  interface Assert {
    (value: unknown, message?: string): asserts value;
    equal<T>(actual: unknown, expected: T, message?: string): asserts actual is T;
    strictEqual<T>(actual: unknown, expected: T, message?: string): asserts actual is T;
    notEqual(actual: unknown, expected: unknown, message?: string): void;
    deepEqual<T>(actual: unknown, expected: T, message?: string): asserts actual is T;
    ok(value: unknown, message?: string): asserts value;
    match(value: string, pattern: RegExp, message?: string): void;
    throws(
      fn: () => unknown,
      expected?: ((err: unknown) => boolean) | (abstract new (...args: never[]) => Error),
      message?: string,
    ): void;
    rejects(
      fn: Promise<unknown> | (() => Promise<unknown>),
      expected?: ((err: unknown) => boolean) | (abstract new (...args: never[]) => Error),
      message?: string,
    ): Promise<void>;
  }
  const assert: Assert;
  export default assert;
}

declare module 'node:fs' {
  export function existsSync(path: string): boolean;
  export function readFileSync(path: string): Uint8Array<ArrayBuffer>;
}

declare module 'node:path' {
  export function dirname(p: string): string;
  export function resolve(...paths: string[]): string;
}

declare module 'node:url' {
  export function fileURLToPath(url: string | URL): string;
}

declare module 'node:http' {
  export interface IncomingMessage {
    readonly method?: string;
    readonly url?: string;
    readonly headers: Record<string, string | string[] | undefined>;
    on(event: 'data', listener: (chunk: Uint8Array) => void): this;
    on(event: 'end', listener: () => void): this;
    on(event: 'close', listener: () => void): this;
  }
  export interface ServerResponse {
    writeHead(statusCode: number, headers?: Record<string, string>): this;
    write(chunk: string | Uint8Array, callback?: () => void): boolean;
    end(chunk?: string | Uint8Array): this;
    destroy(): this;
  }
  export interface AddressInfo {
    readonly address: string;
    readonly family: string;
    readonly port: number;
  }
  export interface Server {
    listen(port: number, host: string, listeningListener?: () => void): this;
    address(): AddressInfo | string | null;
    close(callback?: (err?: Error) => void): this;
    closeAllConnections?(): void;
  }
  export function createServer(
    listener: (req: IncomingMessage, res: ServerResponse) => void,
  ): Server;
}
