/// Standalone Flutter showcase for `nativeview_text_input_flutter`.
library;

import 'package:flutter/material.dart';

import 'src/screen.dart';

void main() => runApp(const TextInputShowcaseApp());

/// Root Material app hosting [TextInputShowcaseScreen].
final class TextInputShowcaseApp extends StatelessWidget {
  const TextInputShowcaseApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView TextInput Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData.dark(useMaterial3: true).copyWith(
        scaffoldBackgroundColor: const Color(0xFF0F172A),
        colorScheme: const ColorScheme.dark(
          primary: Color(0xFF38BDF8),
          surface: Color(0xFF1E293B),
        ),
      ),
      home: const TextInputShowcaseScreen(),
    );
  }
}
