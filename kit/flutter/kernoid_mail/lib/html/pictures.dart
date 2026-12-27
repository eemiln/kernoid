// SPDX-License-Identifier: MIT
// The pictures of a mail. A few bytes may describe a picture of any size: how large it is is read before it is decoded.
import 'dart:async';
import 'dart:collection';
import 'dart:math';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';

import 'remote.dart';

/// A picture with more pixels than this is not decoded at all – decoding takes four bytes for each.
const maxPicturePixels = 32 * 1000 * 1000;

/// As many pixels a picture keeps in memory; a larger one is made smaller.
const maxKeptPixels = 4 * 1000 * 1000;

/// As many pixels all the pictures of a mail keep together.
const maxMailPixels = 40 * 1000 * 1000;

/// As many bytes a picture has, encoded.
const maxPictureBytes = 20 * 1024 * 1024;

/// As many bytes all the pictures of a mail may load from the internet together.
const maxMailBytes = 50 * 1024 * 1024;

/// As many pictures a mail may load from the internet.
const maxMailPictures = 300;

/// As many pictures of a mail are loaded and decoded at once; the others wait.
const maxPicturesAtOnce = 5;

/// A picture that is not shown for its size, or because the others of the mail left no room for it.
class PictureTooLarge implements Exception {
  const PictureTooLarge();

  @override
  String toString() => 'the picture is too large to show';
}

/// Loads the picture at `uri`: tells `read` of every piece that arrives, which may refuse more, and ends with an
/// error when `stop` does.
typedef Fetch = Future<Uint8List> Function(
  Uri uri, {
  required void Function(int bytes) read,
  required Future<void> stop,
});

/// What the pictures of one mail share: what they may load and keep, and that they are loaded a few at a time and
/// decoded one after the other.
class PictureRoom {
  PictureRoom({this._fetch = fetchPicture});

  final Fetch _fetch;
  final _stop = Completer<void>();
  final _asked = <Uri>{};
  int _bytes = maxMailBytes;
  final _remote = _Places(maxPicturesAtOnce);
  final _within = _Places(maxPicturesAtOnce);
  int _pixels = maxMailPixels;
  final _taken = <MailPicture, int>{};
  Future<void> _last = Future.value();

  /// The mail is closed: nothing is loaded for it any more, and what is on its way is given up.
  void close() {
    if (!_stop.isCompleted) _stop.complete();
  }

  /// Runs `work` once it is among the first few. What is `within` the mail does not wait for what is not.
  Future<T> inPlace<T>(Future<T> Function() work, {bool within = false}) => (within ? _within : _remote).run(() {
    if (_stop.isCompleted) throw const PictureRefused('the mail was closed');
    return work();
  });

  /// The picture at `uri`, if the mail may load that much.
  Future<Uint8List> load(Uri uri) {
    if (!_asked.contains(uri) && _asked.length >= maxMailPictures) throw const PictureTooLarge();
    _asked.add(uri);
    return _fetch(uri, read: _read, stop: _stop.future);
  }

  void _read(int bytes) {
    _bytes -= bytes;
    if (_bytes < 0) throw const PictureTooLarge();
  }

  /// Runs `work` after what was asked for before it.
  Future<T> inTurn<T>(Future<T> Function() work) {
    final result = _last.then((_) => work());
    _last = result.then<void>((_) {}, onError: (_) {});
    return result;
  }

  /// The size `picture`, `width` by `height`, is decoded to. One that is decoded again takes no more room.
  ui.TargetImageSize take(MailPicture picture, int width, int height) {
    if (width * height > maxPicturePixels) throw const PictureTooLarge();
    final scale = min(1.0, sqrt(maxKeptPixels / (width * height)));
    final (w, h) = (max(1, (width * scale).floor()), max(1, (height * scale).floor()));
    final before = _taken[picture] ?? 0;
    if (w * h - before > _pixels) throw const PictureTooLarge();
    _pixels -= w * h - before;
    _taken[picture] = w * h;
    return ui.TargetImageSize(width: w, height: h);
  }
}

/// Lets a few at a time do their work; the others wait in turn.
class _Places {
  _Places(this._free);

  int _free;
  final _waiting = Queue<Completer<void>>();

  Future<T> run<T>(Future<T> Function() work) async {
    if (_free > 0) {
      _free--;
    } else {
      final place = Completer<void>();
      _waiting.add(place);
      await place.future;
    }
    try {
      return await work();
    } finally {
      if (_waiting.isEmpty) {
        _free++;
      } else {
        _waiting.removeFirst().complete();
      }
    }
  }
}

/// A picture of a mail: within it (`data:`), or on the internet.
@immutable
sealed class MailPicture extends ImageProvider<MailPicture> {
  const MailPicture(this.room);

  final PictureRoom room;

  Future<Uint8List> _read();

  @override
  Future<MailPicture> obtainKey(ImageConfiguration configuration) => SynchronousFuture(this);

  @override
  ImageStreamCompleter loadImage(MailPicture key, ImageDecoderCallback decode) =>
      MultiFrameImageStreamCompleter(codec: _load(decode), scale: 1);

  Future<ui.Codec> _load(ImageDecoderCallback decode) async {
    try {
      return await room.inPlace(within: this is DataPicture, () async {
        final bytes = await _read();
        if (bytes.length > maxPictureBytes) throw const PictureTooLarge();
        return room.inTurn(() async {
          final buffer = await ui.ImmutableBuffer.fromUint8List(bytes);
          return _Decoded.of(await decode(buffer, getTargetSize: (width, height) => room.take(this, width, height)));
        });
      });
    } catch (_) {
      // What failed is not kept: it is tried anew when the mail is opened again.
      scheduleMicrotask(() => PaintingBinding.instance.imageCache.evict(this));
      rethrow;
    }
  }
}

/// A codec whose first frame is there already: pictures of a mail are decoded one at a time, not only begun so.
class _Decoded implements ui.Codec {
  _Decoded._(this._codec, this._first);

  static Future<ui.Codec> of(ui.Codec codec) async => _Decoded._(codec, await codec.getNextFrame());

  final ui.Codec _codec;
  ui.FrameInfo? _first;

  @override
  int get frameCount => _codec.frameCount;

  @override
  int get repetitionCount => _codec.repetitionCount;

  @override
  Future<ui.FrameInfo> getNextFrame() {
    final first = _first;
    _first = null;
    return first == null ? _codec.getNextFrame() : Future.value(first);
  }

  @override
  void dispose() {
    _first?.image.dispose();
    _codec.dispose();
  }
}

/// A picture within the mail.
class DataPicture extends MailPicture {
  const DataPicture._(this.source, super.room);

  final String source;

  /// Null if `source` is no picture that is shown.
  static DataPicture? of(String source, PictureRoom room) {
    final comma = source.indexOf(',');
    if (comma < 5 || comma > 200) return null;
    final type = source.substring(5, comma).trim().toLowerCase();
    return type.startsWith('image/') && !type.contains('svg') ? DataPicture._(source, room) : null;
  }

  /// In an isolate of its own where it takes a while.
  @override
  Future<Uint8List> _read() async {
    if (source.length > maxPictureBytes ~/ 3 * 4 + 1000) throw const PictureTooLarge();
    return source.length < 50000 ? _decode(source) : compute(_decode, source);
  }

  static Uint8List _decode(String source) => UriData.parse(source.replaceAll(RegExp(r'\s'), '')).contentAsBytes();

  @override
  bool operator ==(Object other) => other is DataPicture && other.room == room && other.source == source;

  @override
  int get hashCode => Object.hash(room, source);
}

/// A picture on the internet, for a mail whose reader wants to see them.
class RemotePicture extends MailPicture {
  const RemotePicture(this.uri, super.room);

  final Uri uri;

  @override
  Future<Uint8List> _read() => room.load(uri);

  @override
  bool operator ==(Object other) => other is RemotePicture && other.room == room && other.uri == uri;

  @override
  int get hashCode => Object.hash(room, uri);
}
