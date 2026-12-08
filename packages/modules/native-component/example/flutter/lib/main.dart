/// Standalone interactive Flutter showcase for `nativeview_native_component_flutter`.
library;

import 'package:flutter/material.dart';

import 'src/screen.dart';

void main() => runApp(const NativeComponentShowcaseApp());

/// Root Material app hosting [ShowcaseScreen].
final class NativeComponentShowcaseApp extends StatelessWidget {
  const NativeComponentShowcaseApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Native Component Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData.dark(useMaterial3: true).copyWith(
        scaffoldBackgroundColor: const Color(0xFF0F172A),
        colorScheme: const ColorScheme.dark(
          primary: Color(0xFF38BDF8),
          surface: Color(0xFF1E293B),
        ),
      ),
      home: const ShowcaseScreen(),
    );
  }
}
