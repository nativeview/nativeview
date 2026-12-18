import 'package:nativeview_ai_dart/nativeview_ai_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

Future<void> main() async {
  final host = DartAiHost(
    adapter: InMemoryAiAdapter(
      cannedResponse: 'Summary: Summarize release notes',
    ),
  );
  host.registerDefault();
  try {
    // #region quickstart
    final ai = AiClient();

    if (ai.availability() != AiAvailability.available) return;

    final response = await ai.generateText(
      const AiGenerationRequest(
        systemPrompt: 'Be concise.',
        messages: [
          AiMessage(role: AiMessageRole.user, content: 'Summarize release notes'),
        ],
        locality: AiLocality.preferLocal,
      ),
    );
    // #endregion quickstart

    if (response.text != 'Summary: Summarize release notes') {
      throw StateError('unexpected response: ${response.text}');
    }
    print('Dart AiClient example passed: output=${response.text}');
  } finally {
    NvServiceRegistry.clear();
  }
}
