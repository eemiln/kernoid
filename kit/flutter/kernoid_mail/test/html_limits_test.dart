// SPDX-License-Identifier: MIT
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_localizations/flutter_localizations.dart' show GlobalWidgetsLocalizations;
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_mail/html/pictures.dart';
import 'package:kernoid_mail/html/reader.dart';
import 'package:kernoid_mail/html_body.dart';
import 'package:kernoid_mail/mail.dart' show textPieces;
import 'package:kernoid_ui/ui.dart' show KApp, KThemeMode, KScaffold;

Widget _app(String html, {VoidCallback? onText}) => KApp(
  mode: KThemeMode.light,
  onGenerateTitle: (_) => 'kernoid',
  localizationsDelegates: const [AppLocalizations.delegate, GlobalWidgetsLocalizations.delegate],
  supportedLocales: const [Locale('en')],
  home: KScaffold(
    body: SingleChildScrollView(
      child: HtmlBody(html: html, onText: onText),
    ),
  ),
);

/// A black and white PNG of `width` by `height`: a few kilobytes, whatever its size.
String _picture(int width, int height, {int mark = 0}) {
  List<int> number(int value) => [value >> 24 & 255, value >> 16 & 255, value >> 8 & 255, value & 255];
  List<int> chunk(String type, List<int> data) {
    final all = [...ascii.encode(type), ...data];
    var sum = 0xFFFFFFFF;
    for (final byte in all) {
      sum ^= byte;
      for (var bit = 0; bit < 8; bit++) {
        sum = sum & 1 == 1 ? (sum >> 1) ^ 0xEDB88320 : sum >> 1;
      }
    }
    return [...number(data.length), ...all, ...number(sum ^ 0xFFFFFFFF)];
  }

  final lines = Uint8List(((width + 7) ~/ 8 + 1) * height)..[1] = mark;
  final png = [
    137, 80, 78, 71, 13, 10, 26, 10, //
    ...chunk('IHDR', [...number(width), ...number(height), 1, 0, 0, 0, 0]),
    ...chunk('IDAT', ZLibEncoder(level: 9).convert(lines)),
    ...chunk('IEND', const []),
  ];
  return '<img src="data:image/png;base64,${base64.encode(png)}">';
}

/// The pictures drawn, once `done` holds.
Future<List<(int, int)>> _drawn(WidgetTester tester, String html, bool Function(List<(int, int)>) done) async {
  List<(int, int)> now() => [
    for (final raw in tester.widgetList<RawImage>(find.byType(RawImage)))
      if (raw.image case final image?) (image.width, image.height),
  ];
  await tester.pumpWidget(_app(html));
  await tester.pump();
  for (var i = 0; i < 200 && !done(now()); i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 50)));
    await tester.pump();
  }
  return now();
}

void main() {
  final tooLarge = find.text('This image is too large to show.');

  testWidgets('a picture of too many pixels is not decoded, and the mail says so', (tester) async {
    final html = '<p>before</p>${_picture(8000, 8000)}<p>after</p>';
    expect(html.length, lessThan(20000));
    expect(await _drawn(tester, html, (_) => tooLarge.evaluate().isNotEmpty), isEmpty);
    expect(tooLarge, findsOneWidget);
    expect(find.text('after', findRichText: true), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a large picture is kept smaller, in its shape', (tester) async {
    final [(width, height)] = await _drawn(tester, _picture(6000, 3000), (drawn) => drawn.isNotEmpty);
    expect(width * height, lessThanOrEqualTo(maxKeptPixels));
    expect(width / height, closeTo(2, 0.01));
    final small = await _drawn(tester, _picture(30, 20), (drawn) => drawn.contains((30, 20)));
    expect(small, [(30, 20)]);
  });

  testWidgets('all the pictures of a mail together keep no more than they may', (tester) async {
    final html = [for (var i = 0; i < 14; i++) _picture(2000, 2000, mark: i)].join();
    final drawn = await _drawn(tester, html, (_) => tooLarge.evaluate().length == 4);
    expect(drawn, hasLength(10));
    expect(tooLarge, findsNWidgets(4));
  });

  testWidgets('a mail of too many elements or too much text says so and offers its text', (tester) async {
    for (final html in [
      '<p>x' * maxNodes,
      '<b><i><u><s>${'<p>' * maxNodes}',
      'word ' * (maxText ~/ 4),
      ' ' * (maxText + 1),
    ]) {
      var asked = 0;
      await tester.pumpWidget(_app(html, onText: () => asked++));
      await tester.pump();
      expect(find.textContaining('too large to show as it was designed'), findsOneWidget);
      expect(find.byType(RichText).evaluate().length, lessThan(20));
      await tester.tap(find.byKey(const ValueKey('show-text')));
      expect(asked, 1);
    }
    await tester.pumpWidget(_app('<p>x' * 1000));
    await tester.pump();
    expect(find.textContaining('too large'), findsNothing);
  });

  test('mails as they come are far from the limits', () {
    for (final file in Directory('test/mails').listSync().whereType<File>()) {
      expect(readHtml(file.readAsStringSync(), nodes: maxNodes ~/ 10, text: maxText ~/ 10).isCut, isFalse);
    }
  });

  test('a long text is shown in pieces, with nothing lost', () {
    expect(textPieces('a\nb'), ['a\nb']);
    final lines = [for (var i = 0; i < 5000; i++) 'line $i'].join('\n');
    final pieces = textPieces(lines);
    expect(pieces.join('\n'), lines);
    expect(pieces.every((piece) => piece.length <= 4000), isTrue);
    final word = '\u{1F600}' * 20000;
    expect(textPieces(word).join(), word);
    expect(textPieces(word).every((piece) => piece.runes.every((rune) => rune == 0x1F600)), isTrue);
  });
}
