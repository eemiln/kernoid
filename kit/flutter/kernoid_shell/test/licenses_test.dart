// SPDX-License-Identifier: MIT
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_localizations/flutter_localizations.dart' show GlobalWidgetsLocalizations;
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_shell/pages/settings.dart';
import 'package:kernoid_ui/ui.dart';

void main() {
  testWidgets('the settings lead to the licences of what is in the app', (tester) async {
    LicenseRegistry.addLicense(
      () => Stream.fromIterable(const [
        LicenseEntryWithLineBreaks([
          'hayro',
          'Zebra',
        ], 'Permission is hereby granted.\n\nThe software is provided as is.'),
        LicenseEntryWithLineBreaks(['hayro'], 'A second one.'),
      ]),
    );
    await tester.pumpWidget(
      KApp(
        mode: KThemeMode.light,
        onGenerateTitle: (_) => 'test',
        localizationsDelegates: const [AppLocalizations.delegate, GlobalWidgetsLocalizations.delegate],
        supportedLocales: AppLocalizations.supportedLocales,
        home: const SettingsPage(),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('licenses')));
    await tester.pumpAndSettle();
    expect(find.text('hayro'), findsOneWidget);
    expect(find.text('Zebra'), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('licenses-hayro')));
    await tester.pumpAndSettle();
    expect(find.text('Permission is hereby granted.'), findsOneWidget);
    expect(find.text('The software is provided as is.'), findsOneWidget);
    expect(find.text('A second one.'), findsOneWidget);
  });

  test('the packages name their licences to Flutter, in the form it reads', () {
    for (final (path, names) in [
      (
        '../kernoid_bridge/licenses/rust.txt',
        ['hayro', 'pdf.js (in hayro)', 'Foxit fonts (in hayro)', 'rustls', "Rust's standard library"],
      ),
      ('../kernoid_ui/licenses/looks.txt', ['IBM Plex', 'Lucide']),
    ]) {
      final file = File(path);
      final package = file.parent.parent;
      expect(
        File('${package.path}/pubspec.yaml').readAsStringSync(),
        contains('- licenses/${file.uri.pathSegments.last}'),
      );
      final found = <String>{};
      for (final part in file.readAsStringSync().split('\n${'-' * 80}\n')) {
        final split = part.indexOf('\n\n');
        expect(split, greaterThan(0));
        expect(part.substring(split).trim(), isNotEmpty);
        found.addAll(part.substring(0, split).split('\n'));
      }
      expect(found, containsAll(names));
    }
  });
}
