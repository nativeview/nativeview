import 'package:nativeview_ai_dart/nativeview_ai_dart.dart';
import 'package:nativeview_host/ffi.dart' show nvSurfaceToken;
import 'package:test/test.dart';

void main() {
  test('DartAiHost defaults to unavailable', () {
    final host = DartAiHost();
    final surface = nvSurfaceToken();
    expect(host.availability(surface), AiAvailability.unavailable);
    expect(host.capabilities(surface).supportsTextGeneration, isFalse);
  });

  test('DartAiHost delegates to InMemoryAiAdapter', () async {
    final adapter = InMemoryAiAdapter(
      cannedResponse: 'Hello from Dart',
      cannedReplies: const [
        SmartReplySuggestion(text: 'Sounds good!', confidence: 0.9),
      ],
    );
    final client = DartAiHost(adapter: adapter).toClient();
    expect(client.availability(), AiAvailability.available);

    final gen = await client.generateText(
      const AiGenerationRequest(
        messages: [AiMessage(role: AiMessageRole.user, content: 'Hi')],
      ),
    );
    expect(gen.text, 'Hello from Dart');

    final replies = await client.suggestReplies(
      const SmartReplyRequest(
        entries: [
          SmartReplyEntry(
            senderId: 'u1',
            text: 'Lunch at noon?',
            isSelf: false,
            sentAtUnixMs: 1,
          ),
        ],
        maxSuggestions: 3,
      ),
    );
    expect(replies.map((r) => r.text).toList(), ['Sounds good!']);
  });
}
