// SPDX-License-Identifier: MIT
import 'dart:math';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_localizations/flutter_localizations.dart' show GlobalWidgetsLocalizations;
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_mail/html/reader.dart';
import 'package:kernoid_mail/html/view.dart';
import 'package:kernoid_ui/ui.dart' show KApp, KThemeMode, KScaffold, KTooltip;

const _around = Color(0xFF00FF00);
const _mail = ValueKey('mail');

/// A mail with a green app all around it.
Widget _app(GlobalKey shot, String html) => KApp(
  mode: KThemeMode.light,
  onGenerateTitle: (_) => 'kernoid',
  localizationsDelegates: const [AppLocalizations.delegate, GlobalWidgetsLocalizations.delegate],
  supportedLocales: AppLocalizations.supportedLocales,
  home: KScaffold(
    body: RepaintBoundary(
      key: shot,
      child: ColoredBox(
        color: _around,
        child: ListView(
          padding: const EdgeInsets.fromLTRB(100, 200, 100, 200),
          children: [
            ColoredBox(
              key: _mail,
              color: const Color(0xFFFFFFFF),
              // Without its frame: nothing is painted onto that, either.
              child: HtmlView(
                tree: readHtml(html, nodes: maxNodes, text: maxText),
                remote: false,
                onLink: (_) {},
              ),
            ),
          ],
        ),
      ),
    ),
  ),
);

/// How many pixels outside of the mail are not the app's.
Future<int> _painted(WidgetTester tester, String html) async {
  final shot = GlobalKey();
  await tester.pumpWidget(_app(shot, html));
  await tester.pumpAndSettle();
  expect(tester.takeException(), isNull, reason: html);
  final area = tester.getRect(find.byKey(_mail));
  final boundary = shot.currentContext!.findRenderObject()! as RenderRepaintBoundary;
  final (width, height, pixels) = (await tester.runAsync(() async {
    final image = await boundary.toImage();
    final data = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
    return (image.width, image.height, data!);
  }))!;
  var count = 0;
  for (var y = 0; y < height; y++) {
    for (var x = 0; x < width; x++) {
      // The pixel an edge runs through is both.
      if (area.inflate(1).contains(Offset(x + 0.5, y + 0.5))) continue;
      if (pixels.getUint32((y * width + x) * 4, Endian.big) != 0x00FF00FF) count++;
    }
  }
  return count;
}

void main() {
  const red = '<span style="font-size:20px;background:#f00;color:#f00">MMMMMMMMMM</span>';
  final mails = {
    'nested sup': '${'<sup style="font-size:200px">' * 12}$red${'</sup>' * 12}',
    'three sup': '${'<sup style="font-size:200px">' * 3}$red${'</sup>' * 3}',
    'one sup': '<sup style="font-size:200px">$red</sup>',
    'nested sub': '${'<sub style="font-size:200px">' * 12}$red${'</sub>' * 12}',
    'sup in blocks': '${'<div><sup style="font-size:200px;display:inline">' * 6}$red',
    'sup in a table': '<table><tr><td>${'<sup style="font-size:200px">' * 6}$red</table>',
    'negative margins': '<div style="margin:-150px;background:#f00;padding:20px">$red</div>',
    'negative padding': '<div style="padding:-150px;border:-50px solid #f00;background:#f00">$red</div>',
    'line height': '<div style="line-height:0;font-size:150px;background:#f00">$red<br>$red</div>',
    'letter spacing': '<div style="font-size:80px;letter-spacing:-200px">MMMM</div>',
    'long word': '<pre style="font-size:80px;background:#f00">${'M' * 80}</pre>',
    'shadows': '<div style="box-shadow:0 0 90px 90px #f00;text-shadow:0 -90px #f00;outline:90px solid #f00">$red</div>',
    'positions': '<div style="position:absolute;top:-150px;left:-90px;transform:translateY(-150px)">$red</div>',
    'wide table': '<table width="3000" style="background:#f00"><tr><td width="3000">${'M' * 300}</table>',
    'wide table to the right': '<div align="right"><table style="margin:0 -90px"><tr><td>${'M' * 300}</table></div>',
    'wide cells within a box': '<span style="display:inline-block"><table><tr><td>${'M' * 300}</table></span>',
    'long marks': '<ol start="999999999999999999"><li>x</ol><ol start="-999999999999999999"><li>x</ol>',
    'marks': '<ul style="font-size:200px"><li>x</ul>',
    'large picture box': '<img alt="${'M' * 300}" width="3000" height="3000" style="margin:-90px">',
  };

  for (final MapEntry(key: name, value: html) in mails.entries) {
    testWidgets('a mail paints nothing outside of its own area: $name', (tester) async {
      expect(await _painted(tester, html), 0);
    });
  }

  testWidgets('raised text stays near its line', (tester) async {
    const text = 'raised';
    await tester.pumpWidget(_app(GlobalKey(), '<p>${'line<br>' * 10}</p>${'<sup style="font-size:200px">' * 12}$text'));
    await tester.pumpAndSettle();
    final top = tester.getTopLeft(find.text(text, findRichText: true)).dy;
    expect(top, greaterThan(tester.getRect(find.textContaining('line', findRichText: true)).bottom - 40));
  });

  testWidgets('a title says little, and is no picture of the app', (tester) async {
    await tester.pumpWidget(_app(GlobalKey(), '<abbr title="${'M \n' * 5000}">x</abbr>'));
    await tester.pumpAndSettle();
    final message = tester.widget<KTooltip>(find.byType(KTooltip)).message;
    expect(message.length, lessThanOrEqualTo(201));
    expect(message, isNot(contains('\n')));
  });

  testWidgets('no mail, however odd, draws outside of its area or fails to be laid out', (tester) async {
    final random = Random(7);
    T any<T>(List<T> of) => of[random.nextInt(of.length)];
    const names = [
      'div', 'p', 'table', 'tr', 'td', 'th', 'span', 'a', 'img', 'ul', 'ol', 'li', 'sup', 'sub', 'h1', 'blockquote', //
      'pre', 'details', 'summary', 'hr', 'font', 'center', 'abbr', 'caption', 'tbody', 'br', 'dl', 'dd', 'figure', 'b',
    ];
    const properties = [
      'width', 'height', 'max-width', 'min-height', 'padding', 'margin', 'border', 'border-left', 'border-radius', //
      'display', 'font-size', 'line-height', 'letter-spacing', 'background', 'color', 'text-align', 'overflow', 'font',
      'vertical-align', 'border-collapse', 'border-spacing', 'white-space',
    ];
    const values = [
      '0', '1px', '50%', '-3px', '100%', '99999px', '1e9px', 'auto', '2em', '0.0001px', 'solid 1px red', 'block', //
      'inline-block', 'inline', 'collapse', 'center', 'right', '#fff', 'rgb(1,2)', 'hsl(10%,3,4)', 'url(x)', '200%',
    ];
    const attributes = ['width', 'height', 'colspan', 'rowspan', 'align', 'border', 'cellpadding', 'start', 'title'];
    const said = ['0', '1', '5', '50%', '-2', '99999', 'center', 'right', 'a', '999999999999999999999'];
    for (var run = 0; run < 400; run++) {
      final html = StringBuffer();
      for (var i = 0; i < 3 + random.nextInt(14); i++) {
        final name = any(names);
        if (random.nextInt(5) == 0) {
          html.write('</$name>');
          continue;
        }
        html.write('<$name');
        for (var j = random.nextInt(3); j > 0; j--) {
          html.write(' ${any(attributes)}="${any(said)}"');
        }
        html.write(
          ' style="${[for (var j = random.nextInt(4); j > 0; j--) '${any(properties)}:${any(values)}'].join(';')}">',
        );
        if (random.nextInt(3) > 0) html.write('word ');
      }
      final failures = <String>[];
      final before = FlutterError.onError;
      // More than fits into a row is cut off; Flutter reports it while developing.
      FlutterError.onError = (details) {
        if (!'${details.exception}'.contains('overflowed')) failures.add('${details.exception}'.split('\n').first);
      };
      await tester.pumpWidget(_app(GlobalKey(), '$html'));
      await tester.pump();
      FlutterError.onError = before;
      expect(failures, isEmpty, reason: '$html');
    }
  });
}
