// SPDX-License-Identifier: MIT
import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_shell/widgets/drop.dart';
import 'package:kernoid_ui/ui.dart';

/// Says to the app what the system's side would.
Future<void> _say(WidgetTester tester, String method, [Offset? place, List<String>? paths]) async {
  const codec = StandardMethodCodec();
  await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
    'dev.kernoid.kernoid_shell/drop',
    codec.encodeMethodCall(
      MethodCall(method, {
        // The system counts in pixels of the screen.
        if (place != null) 'x': place.dx * tester.view.devicePixelRatio,
        if (place != null) 'y': place.dy * tester.view.devicePixelRatio,
        'paths': ?paths,
      }),
    ),
    (_) {},
  );
  await tester.pump();
}

void main() {
  final heard = <Object>[];
  setUp(heard.clear);

  /// The target is 200 by 100, at (100, 50).
  Widget app({bool enabled = true}) => KApp(
    mode: KThemeMode.light,
    onGenerateTitle: (_) => 'kernoid',
    localizationsDelegates: const [DefaultWidgetsLocalizations.delegate],
    supportedLocales: const [Locale('en')],
    home: Stack(
      children: [
        Positioned(
          left: 100,
          top: 50,
          width: 200,
          height: 100,
          child: KFileDrop(
            enabled: enabled,
            onHover: heard.add,
            onDrop: heard.add,
            child: const Text('here', textDirection: TextDirection.ltr),
          ),
        ),
      ],
    ),
  );

  testWidgets('files are taken where they are dropped, and hovering is told once', (tester) async {
    await tester.pumpWidget(app());
    await tester.pump();
    await _say(tester, 'over', const Offset(10, 10));
    expect(heard, isEmpty);
    await _say(tester, 'over', const Offset(101, 51));
    await _say(tester, 'over', const Offset(299, 149));
    expect(heard, [true]);
    await _say(tester, 'over', const Offset(301, 149));
    expect(heard, [true, false]);
    await _say(tester, 'over', const Offset(150, 60));
    await _say(tester, 'dropped', const Offset(150, 60), ['/a b.txt', '/ordner']);
    expect(heard, [
      true,
      false,
      true,
      false,
      ['/a b.txt', '/ordner'],
    ]);
  });

  testWidgets('Linux says that they left before it says that they were dropped', (tester) async {
    await tester.pumpWidget(app());
    await tester.pump();
    await _say(tester, 'over', const Offset(150, 60));
    await _say(tester, 'left');
    await _say(tester, 'dropped', const Offset(150, 60), ['/a']);
    expect(heard, [
      true,
      false,
      ['/a'],
    ]);
  });

  testWidgets('beside it, without files, switched off or under another page nothing is taken', (tester) async {
    await tester.pumpWidget(app());
    await tester.pump();
    await _say(tester, 'dropped', const Offset(10, 10), ['/a']);
    await _say(tester, 'dropped', const Offset(150, 60), []);
    expect(heard, isEmpty);

    await _say(tester, 'over', const Offset(150, 60));
    await tester.pumpWidget(app(enabled: false));
    await tester.pump();
    await _say(tester, 'dropped', const Offset(150, 60), ['/a']);
    expect(heard, [true, false]);

    await tester.pumpWidget(app());
    await tester.pump();
    final navigator = Navigator.of(tester.element(find.byType(KFileDrop)));
    final page = navigator.push(KPageRoute<void>(builder: (_) => const SizedBox.expand()));
    await tester.pumpAndSettle();
    await _say(tester, 'over', const Offset(150, 60));
    await _say(tester, 'dropped', const Offset(150, 60), ['/a']);
    expect(heard, [true, false]);
    navigator.pop();
    await page;
    await tester.pumpAndSettle();

    await tester.pumpWidget(const SizedBox());
    await _say(tester, 'dropped', const Offset(150, 60), ['/a']);
    expect(heard, [true, false]);
  });

  testWidgets('the system hears that a drop is over when its files were read', (tester) async {
    final read = Completer<void>();
    await tester.pumpWidget(
      KApp(
        mode: KThemeMode.light,
        onGenerateTitle: (_) => 'kernoid',
        localizationsDelegates: const [DefaultWidgetsLocalizations.delegate],
        supportedLocales: const [Locale('en')],
        home: KFileDrop(onDrop: (_) => read.future, child: const SizedBox.expand()),
      ),
    );
    await tester.pump();
    var answered = false;
    unawaited(
      tester.binding.defaultBinaryMessenger.handlePlatformMessage(
        'dev.kernoid.kernoid_shell/drop',
        const StandardMethodCodec().encodeMethodCall(
          const MethodCall('dropped', {
            'x': 9.0,
            'y': 9.0,
            'paths': ['/a'],
          }),
        ),
        (_) => answered = true,
      ),
    );
    await tester.pump(const Duration(seconds: 5));
    expect(answered, isFalse);
    read.complete();
    await tester.pump();
    expect(answered, isTrue);
  });
}
