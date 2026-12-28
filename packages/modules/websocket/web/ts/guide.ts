import type { SocketOptions } from './websocket_hybrid.generated.ts';

// #region connect
const options: SocketOptions = {
  url: 'wss://chat.example.test/room',
  authorization: null,
  origin: null,
  allowLoopback: false,
  retry: null,
};
// #endregion connect

// #region retry
options.retry = { initialMs: 250, limitMs: 4000, attempts: 5 };
// #endregion retry

export { options };
