// SPDX-License-Identifier: MIT
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_shell/app/window.dart';

void main() {
  final messenger = TestWidgetsFlutterBinding.ensureInitialized().defaultBinaryMessenger;
  const channel = MethodChannel('dev.kernoid.kernoid_shell/window');
  tearDown(() {
    debugDefaultTargetPlatformOverride = null;
    messenger.setMockMethodCallHandler(channel, null);
  });

  test('the window is brought to the front where the browser lies over it', () async {
    final asked = <String>[];
    for (final system in TargetPlatform.values) {
      debugDefaultTargetPlatformOverride = system;
      messenger.setMockMethodCallHandler(channel, (call) async {
        asked.add('${system.name}: ${call.method}');
        return null;
      });
      await bringToFront();
    }
    expect(asked, unorderedEquals(['linux: front', 'windows: front']));
  });

  test('a system that cannot do it does not fail the login', () async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    await bringToFront();
    messenger.setMockMethodCallHandler(channel, (_) async => throw PlatformException(code: 'no'));
    await bringToFront();
  });
}
