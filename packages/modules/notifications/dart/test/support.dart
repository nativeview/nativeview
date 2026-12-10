/// Shared matchers for the notifications Dart test suites.
library;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

Matcher throwsStatus(ModStatus status) =>
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', status.code));

final Matcher throwsInvalid = throwsStatus(ModStatus.invalidArg);
