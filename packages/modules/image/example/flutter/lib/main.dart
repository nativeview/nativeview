import 'package:flutter/widgets.dart';

import 'src/screen.dart';
import 'src/state.dart';

export 'src/screen.dart';
export 'src/stage.dart';
export 'src/state.dart';

void main() {
  runApp(const ImageShowcaseApp(initialConfig: ImageShowcaseConfig()));
}
