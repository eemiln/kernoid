// SPDX-License-Identifier: MIT
import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:kernoid_bridge/kernoid_bridge.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_shell/widgets/states.dart';
import 'package:kernoid_ui/ui.dart';

import 'l10n/files_text.dart';

/// A PDF's pages one below the other, on the width of the view, zoomed with two fingers, a pinch or a trackpad – drawn
/// by hayro on the Rust side ([PdfFile]), only those in sight and one after the other.
class PdfView extends StatefulWidget {
  const PdfView({super.key, required this.path, required this.error});

  final String path;

  /// Shown when the file cannot be opened.
  final Widget error;

  @override
  State<PdfView> createState() => _PdfViewState();
}

class _PdfViewState extends State<PdfView> {
  static const _gap = 16.0;

  PdfFile? _file;

  /// Each page's height for a width of 1.
  List<double> _heights = const [];
  PdfError? _error;
  _Missing _missing = _nothing;
  final _transform = TransformationController();
  final _turns = _Turns();

  @override
  void initState() {
    super.initState();
    _open();
  }

  @override
  void didUpdateWidget(PdfView old) {
    super.didUpdateWidget(old);
    if (old.path == widget.path) return;
    _close();
    _file = null;
    _error = null;
    _missing = _nothing;
    _transform.value = Matrix4.identity();
    _open();
  }

  void _again() {
    // Tapped twice.
    if (_error == null) return;
    setState(() => _error = null);
    _open();
  }

  Future<void> _open() async {
    final path = widget.path;
    try {
      returnLargeMemoryAtOnce();
      final file = await PdfFile.open(path: path);
      // Gone, or another file by now.
      if (!mounted || path != widget.path) {
        file.close();
        file.dispose();
        return;
      }
      final sizes = file.sizes();
      setState(() {
        _file = file;
        _heights = [for (var i = 0; i < sizes.length; i += 2) sizes[i + 1] / sizes[i]];
      });
    } catch (error) {
      if (mounted && path == widget.path) setState(() => _error = error is PdfError ? error : PdfError.failed);
    }
  }

  /// What is being drawn stops, and with it the memory it holds is free.
  void _close() {
    _file?.close();
    _file?.dispose();
    // Once its page is no longer drawn. The next file's pages do not wait for it: it is the whole app's, for other views, too.
    unawaited(_turns.take(() async => unawaited(returnFreedMemory())));
  }

  @override
  void dispose() {
    _close();
    _transform.dispose();
    super.dispose();
  }

  void _drawn(_Missing page) {
    final missing = (
      fonts: _missing.fonts || page.fonts,
      images: _missing.images || page.images,
      parts: _missing.parts || page.parts,
    );
    if (missing != _missing) setState(() => _missing = missing);
  }

  /// The mouse wheel turns the pages, as in any document; with Ctrl or ⌘ held it zooms, as InteractiveViewer does.
  void _wheel(PointerSignalEvent event, Size view, double contentHeight) {
    if (event is! PointerScrollEvent) return;
    final keys = HardwareKeyboard.instance;
    if (keys.isControlPressed || keys.isMetaPressed) return;
    GestureBinding.instance.pointerSignalResolver.register(event, (event) {
      final delta = (event as PointerScrollEvent).scrollDelta;
      final m = _transform.value.clone();
      final scale = m.getMaxScaleOnAxis();
      final x = m.getTranslation().x - delta.dx;
      final y = m.getTranslation().y - delta.dy;
      final minX = view.width - view.width * scale;
      final minY = view.height - contentHeight * scale;
      m.setTranslationRaw(x.clamp(minX < 0 ? minX : 0, 0), y.clamp(minY < 0 ? minY : 0, 0), 0);
      _transform.value = m;
    });
  }

  @override
  Widget build(BuildContext context) {
    final all = AppLocalizations.of(context);
    final l = all.filesText;
    switch (_error) {
      case null:
        break;
      case PdfError.password:
        return EmptyView(l.pdfPassword, icon: KIcons.lock);
      case final error when _mayPass(error):
        return EmptyView(
          error == PdfError.busy ? l.pdfBusy : l.pdfTooSlow,
          icon: KIcons.fileX,
          action: KButton(onPressed: _again, label: all.retry),
        );
      case _:
        return widget.error;
    }
    final file = _file;
    if (file == null) return const KLoading();
    final k = context.k;
    return Column(
      children: [
        for (final (missing, text) in [
          (_missing.fonts, l.pdfMissingFonts),
          (_missing.images, l.pdfMissingImages),
          (_missing.parts, l.pdfMissingParts),
        ])
          if (missing)
            Container(
              width: double.infinity,
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
              color: k.raised,
              child: Text(text, style: KText.small(k)),
            ),
        Expanded(
          child: ColoredBox(
            color: k.bg,
            child: LayoutBuilder(builder: (context, constraints) => _pages(file, constraints.biggest)),
          ),
        ),
      ],
    );
  }

  Widget _pages(PdfFile file, Size view) {
    final width = (view.width - 32).clamp(100.0, 1000.0);
    // Where each page begins, and where the last one ends.
    final tops = [_gap];
    for (final height in _heights) {
      tops.add(tops.last + width * height + _gap);
    }
    return InteractiveViewer(
      transformationController: _transform,
      minScale: 1,
      maxScale: 6,
      constrained: false,
      child: Listener(
        onPointerSignal: (event) => _wheel(event, view, tops.last),
        child: SizedBox(
          width: view.width,
          height: tops.last,
          child: AnimatedBuilder(
            animation: _transform,
            builder: (context, _) {
              final scale = _transform.value.getMaxScaleOnAxis();
              final top = -_transform.value.getTranslation().y / scale;
              final height = view.height / scale;
              // Half a view ahead on both sides, so that a page is there before it is reached.
              final range = pagesBetween(tops, top - height / 2, top + height * 1.5);
              return Stack(
                children: [
                  for (var i = range.$1; i < range.$2; i++)
                    Positioned(
                      key: ValueKey(i),
                      top: tops[i],
                      left: (view.width - width) / 2,
                      width: width,
                      height: width * _heights[i],
                      child: _PageView(file: file, page: i, width: width, turns: _turns, onDrawn: _drawn),
                    ),
                ],
              );
            },
          ),
        ),
      ),
    );
  }
}

/// The pages that reach into the stretch from `from` to `to`, as the first and the one after the last; `tops` says where
/// each begins and, at its end, where the last one ends.
@visibleForTesting
(int, int) pagesBetween(List<double> tops, double from, double to) {
  /// The first page that begins after `y`.
  int after(double y) {
    var low = 0;
    var high = tops.length - 1;
    while (low < high) {
      final middle = (low + high) ~/ 2;
      if (tops[middle] > y) {
        high = middle;
      } else {
        low = middle + 1;
      }
    }
    return low;
  }

  return (math.max(0, after(from) - 1), after(to));
}

/// Whether it may go better another time: when another file is done, or the device has less to do.
bool _mayPass(PdfError error) => error == PdfError.busy || error == PdfError.tooSlow;

/// What the pages drawn so far lack.
typedef _Missing = ({bool fonts, bool images, bool parts});

const _Missing _nothing = (fonts: false, images: false, parts: false);

/// Lets the pages draw one after the other: each may take the memory of all.
class _Turns {
  Future<void> _last = Future.value();

  Future<void> take(Future<void> Function() draw) => _last = _last.then((_) => draw());
}

/// One page, drawn once at the pixels its width needs.
class _PageView extends StatefulWidget {
  const _PageView({
    required this.file,
    required this.page,
    required this.width,
    required this.turns,
    required this.onDrawn,
  });

  final PdfFile file;
  final int page;
  final double width;
  final _Turns turns;
  final void Function(_Missing) onDrawn;

  @override
  State<_PageView> createState() => _PageViewState();
}

class _PageViewState extends State<_PageView> {
  ui.Image? _image;
  PdfError? _error;
  int _pixels = 0;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _render();
  }

  @override
  void didUpdateWidget(_PageView old) {
    super.didUpdateWidget(old);
    if (old.width != widget.width) _render();
  }

  void _render() {
    // Sharp when zoomed in a little: twice the pixels of the screen.
    final pixels = (widget.width * MediaQuery.devicePixelRatioOf(context) * 2).round();
    if (pixels == _pixels) return;
    _pixels = pixels;
    widget.turns.take(() async {
      // Out of sight again, or of another width by now.
      if (!mounted || pixels != _pixels) return;
      try {
        final picture = await widget.file.draw(page: widget.page, width: pixels);
        final missing = (fonts: picture.missingFonts, images: picture.missingImages, parts: picture.missingParts);
        final image = await picture.toImage();
        if (!mounted || pixels != _pixels) {
          image.dispose();
          return;
        }
        setState(() {
          _image?.dispose();
          _image = image;
          _error = null;
        });
        widget.onDrawn(missing);
      } catch (error) {
        if (mounted && pixels == _pixels) setState(() => _error = error is PdfError ? error : PdfError.failed);
      }
    });
  }

  void _again() {
    // Tapped twice.
    if (_error == null) return;
    setState(() => _error = null);
    _pixels = 0;
    _render();
  }

  @override
  void dispose() {
    _image?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final all = AppLocalizations.of(context);
    final l = all.filesText;
    final image = _image;
    return Container(
      decoration: const BoxDecoration(
        color: KColor.white,
        boxShadow: [BoxShadow(color: Color(0x33000000), blurRadius: 8, offset: Offset(0, 2))],
      ),
      child: switch (_error) {
        // A picture of another width is still right.
        _ when image != null => RawImage(image: image, fit: BoxFit.fill),
        null || PdfError.closed => const KLoading(),
        final error => Center(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 8),
            // Smaller where the page is flat.
            child: FittedBox(
              fit: BoxFit.scaleDown,
              child: SizedBox(
                width: widget.width - 48,
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      switch (error) {
                        PdfError.tooLarge => l.pdfTooLarge,
                        PdfError.tooSlow => l.pdfTooSlow,
                        PdfError.busy => l.pdfBusy,
                        _ => l.pdfFailed,
                      },
                      textAlign: TextAlign.center,
                      style: const TextStyle(color: KColor.black),
                    ),
                    if (_mayPass(error)) ...[const SizedBox(height: 12), KButton(onPressed: _again, label: all.retry)],
                  ],
                ),
              ),
            ),
          ),
        ),
      },
    );
  }
}
