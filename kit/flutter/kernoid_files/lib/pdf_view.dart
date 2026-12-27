// SPDX-License-Identifier: MIT
import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:kernoid_bridge/kernoid_bridge.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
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
  bool _failed = false;
  bool _missingFonts = false;
  bool _missingImages = false;
  final _transform = TransformationController();
  final _turns = _Turns();

  @override
  void initState() {
    super.initState();
    _open();
  }

  Future<void> _open() async {
    try {
      final file = await PdfFile.open(path: widget.path);
      if (!mounted) {
        file.close();
        file.dispose();
        return;
      }
      final sizes = file.sizes();
      setState(() {
        _file = file;
        _heights = [for (var i = 0; i < sizes.length; i += 2) sizes[i + 1] / sizes[i]];
      });
    } catch (_) {
      if (mounted) setState(() => _failed = true);
    }
  }

  @override
  void dispose() {
    // What is being drawn stops, and with it the memory it holds is free.
    _file?.close();
    _file?.dispose();
    _transform.dispose();
    super.dispose();
  }

  void _drawn(bool missingFonts, bool missingImages) {
    final fonts = _missingFonts || missingFonts;
    final images = _missingImages || missingImages;
    if (fonts == _missingFonts && images == _missingImages) return;
    setState(() {
      _missingFonts = fonts;
      _missingImages = images;
    });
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
    if (_failed) return widget.error;
    final file = _file;
    if (file == null) return const KLoading();
    final k = context.k;
    final l = AppLocalizations.of(context).filesText;
    return Column(
      children: [
        for (final (missing, text) in [(_missingFonts, l.pdfMissingFonts), (_missingImages, l.pdfMissingImages)])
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
  final void Function(bool missingFonts, bool missingImages) onDrawn;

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
        final (fonts, images) = (picture.missingFonts, picture.missingImages);
        final ui.Image image;
        try {
          image = await _toImage(picture);
        } finally {
          picture.dispose();
        }
        if (!mounted || pixels != _pixels) {
          image.dispose();
          return;
        }
        setState(() {
          _image?.dispose();
          _image = image;
          _error = null;
        });
        widget.onDrawn(fonts, images);
      } catch (error) {
        if (mounted && pixels == _pixels) setState(() => _error = error is PdfError ? error : PdfError.failed);
      }
    });
  }

  /// The pixels as an image of the engine.
  static Future<ui.Image> _toImage(PdfPicture picture) async {
    final buffer = await ui.ImmutableBuffer.fromUint8List(picture.pixels);
    final descriptor = ui.ImageDescriptor.raw(
      buffer,
      width: picture.width,
      height: picture.height,
      pixelFormat: ui.PixelFormat.rgba8888,
    );
    try {
      final codec = await descriptor.instantiateCodec();
      try {
        return (await codec.getNextFrame()).image;
      } finally {
        codec.dispose();
      }
    } finally {
      descriptor.dispose();
      buffer.dispose();
    }
  }

  @override
  void dispose() {
    _image?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = AppLocalizations.of(context).filesText;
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
            padding: const EdgeInsets.all(24),
            child: Text(
              switch (error) {
                PdfError.tooLarge => l.pdfTooLarge,
                PdfError.tooSlow => l.pdfTooSlow,
                _ => l.pdfFailed,
              },
              textAlign: TextAlign.center,
              style: const TextStyle(color: KColor.black),
            ),
          ),
        ),
      },
    );
  }
}
