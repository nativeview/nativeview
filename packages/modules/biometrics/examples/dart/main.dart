import 'package:nativeview_biometrics_dart/web.dart';

Future<void> main(List<String> args) async {
  final optionsJson = args.single;
  // #region check
  final options = PasskeyAssertion(optionsJson: optionsJson, rpId: 'example.com',
      userVerification: Verification.requiredValue, conditional: false);
  final response = await BiometricsClient().authenticatePasskey(options);
  // #endregion check
  print("Return the assertion to your relying party (${response.length} characters).");
}
