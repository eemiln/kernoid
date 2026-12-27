// SPDX-License-Identifier: MIT
import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_bridge/kernoid_bridge.dart';
import 'package:kernoid_bridge/src/rust/frb_generated.dart' show RustLibApi;
import 'package:kernoid_files/pdf_view.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_ui/ui.dart';

/// A pixel, where Rust would have it.
final _pixel = ffi.DynamicLibrary.process()
    .lookupFunction<ffi.Pointer<ffi.Uint8> Function(ffi.Size, ffi.Size), ffi.Pointer<ffi.Uint8> Function(int, int)>(
      'calloc',
    )(1, 4);

class _Picture implements PdfPicture {
  _Picture(this.missingFonts, this.missingImages, this.missingParts);

  @override
  final bool missingFonts, missingImages, missingParts;
  @override
  int get width => 1;
  @override
  int get height => 1;
  @override
  int get address => _pixel.address;
  @override
  void dispose() {}
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// One page, drawn as `drawn` says.
class _File implements PdfFile {
  _File(this.drawn, [this.width = 100, this.height = 100]);

  final PdfPicture Function() drawn;
  final double width, height;
  bool closed = false;

  @override
  Float32List sizes() => Float32List.fromList([width, height]);
  @override
  Future<PdfPicture> draw({required int page, required int width}) async => drawn();
  @override
  void close() => closed = true;
  @override
  void dispose() {}
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _Api implements RustLibApi {
  final files = <String, Future<PdfFile> Function()>{};

  @override
  Future<PdfFile> crateApiPdfPdfFileOpen({required String path}) => files[path]!();
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));

  Future<void> show(WidgetTester tester, String path) async {
    await tester.pumpWidget(
      KApp(
        mode: KThemeMode.dark,
        onGenerateTitle: (_) => 'kernoid',
        localizationsDelegates: const [AppLocalizations.delegate, GlobalWidgetsLocalizations.delegate],
        supportedLocales: AppLocalizations.supportedLocales,
        home: PdfView(path: path, error: const Text('unreadable')),
      ),
    );
    // Pictures are decoded beside the test's clock.
    for (var i = 0; i < 5; i++) {
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 10)));
      await tester.pump();
    }
  }

  testWidgets('what a page lacks is told, and nothing where nothing is missing', (tester) async {
    api.files['whole'] = () async => _File(() => _Picture(false, false, false));
    api.files['parts'] = () async => _File(() => _Picture(false, false, true));
    await show(tester, 'parts');
    expect(find.byType(RawImage), findsOneWidget);
    expect(find.textContaining('Parts of this file'), findsOneWidget);
    // Another file in the same view: nothing of the last one stays.
    await show(tester, 'whole');
    expect(find.byType(RawImage), findsOneWidget);
    expect(find.textContaining('Parts of this file'), findsNothing);
  });

  testWidgets('the file that is shown is that of the path, whichever is opened first', (tester) async {
    final slow = Completer<PdfFile>();
    final late = _File(() => _Picture(true, false, false));
    final shown = _File(() => _Picture(false, false, false));
    api.files['slow'] = () => slow.future;
    api.files['quick'] = () async => shown;
    await show(tester, 'slow');
    await show(tester, 'quick');
    slow.complete(late);
    await show(tester, 'quick');
    expect((late.closed, shown.closed), (true, false));
    expect(find.textContaining('text may be missing'), findsNothing);
  });

  testWidgets('why a file is not shown is told', (tester) async {
    for (final (error, text) in [
      (PdfError.password, 'protected with a password'),
      (PdfError.busy, 'Another PDF'),
      (PdfError.unreadable, 'unreadable'),
    ]) {
      api.files['$error'] = () async => throw error;
      await show(tester, '$error');
      expect(find.textContaining(text), findsOneWidget);
    }
    api.files['page'] = () async => _File(() => throw PdfError.busy);
    await show(tester, 'page');
    expect(find.textContaining('Another PDF'), findsOneWidget);
  });

  testWidgets('what may go better another time can be tried again', (tester) async {
    for (final error in [PdfError.busy, PdfError.tooSlow]) {
      var opened = 0;
      var drawn = 0;
      final file = _File(() => drawn++ == 0 ? throw error : _Picture(false, false, false));
      api.files['$error again'] = () async => opened++ == 0 ? throw error : file;
      await show(tester, '$error again');
      // The file, then its page.
      for (var i = 0; i < 2; i++) {
        expect(find.byType(RawImage), findsNothing);
        await tester.tap(find.text('Try again'));
        await show(tester, '$error again');
      }
      expect(find.byType(RawImage), findsOneWidget);
      expect(find.text('Try again'), findsNothing);
    }
    api.files['large'] = () async => _File(() => throw PdfError.tooLarge);
    await show(tester, 'large');
    expect(find.textContaining('memory'), findsOneWidget);
    expect(find.text('Try again'), findsNothing);
  });

  testWidgets('on a flat page trying again is within reach', (tester) async {
    addTearDown(tester.view.reset);
    tester.view.devicePixelRatio = 1;
    // On a phone and a desktop: 360 × 126 and 1000 × 100.
    for (final (view, height) in [(const Size(392, 700), 35.0), (const Size(1200, 700), 10.0)]) {
      tester.view.physicalSize = view;
      var drawn = 0;
      api.files['flat $height'] = () async =>
          _File(() => drawn++ == 0 ? throw PdfError.busy : _Picture(false, false, false), 100, height);
      await show(tester, 'flat $height');
      expect(tester.takeException(), isNull);
      await tester.tap(find.text('Try again'));
      await show(tester, 'flat $height');
      expect(find.byType(RawImage), findsOneWidget);
    }
  });

  testWidgets('two taps open the file once', (tester) async {
    var opened = 0;
    final file = _File(() => _Picture(false, false, false));
    api.files['twice'] = () async => opened++ == 0 ? throw PdfError.busy : file;
    await show(tester, 'twice');
    final button = tester.widget<KButton>(find.byType(KButton));
    button.onPressed!();
    button.onPressed!();
    await show(tester, 'twice');
    expect(opened, 2);
    expect(find.byType(RawImage), findsOneWidget);
  });

  test('only the pages that reach into the view are drawn', () {
    // Three pages of 100, 16 apart, and where the last one ends.
    const tops = [16.0, 132.0, 248.0, 364.0];
    expect(pagesBetween(tops, -50, 10), (0, 0));
    expect(pagesBetween(tops, -50, 50), (0, 1));
    expect(pagesBetween(tops, 0, 1000), (0, 3));
    expect(pagesBetween(tops, 140, 200), (1, 2));
    expect(pagesBetween(tops, 140, 248), (1, 3));
    expect(pagesBetween(tops, 300, 5000), (2, 3));
  });

  test('of many pages few are drawn', () {
    final tops = [for (var i = 0; i <= 20000; i++) 16.0 + i * 116];
    expect(pagesBetween(tops, 1160000, 1161000), (9999, 10009));
    expect(pagesBetween(tops, 1e9, 2e9), (19999, 20000));
  });
}
