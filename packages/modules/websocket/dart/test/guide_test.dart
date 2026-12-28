import 'package:nativeview_websocket_dart/nativeview_websocket_dart.dart';
import 'package:test/test.dart';

void main() {
  test('Create connection options and add a finite retry budget', () {
    // #region connect
    const options = SocketOptions(
      url: 'wss://chat.example.test/room',
      allowLoopback: false,
    );
    // #endregion connect

    // #region retry
    final configured = SocketOptions(
      url: options.url,
      allowLoopback: options.allowLoopback,
      retry: const SocketRetry(initialMs: 250, limitMs: 4000, attempts: 5),
    );
    // #endregion retry
    expect(configured.retry?.attempts, 5);
  });
}
