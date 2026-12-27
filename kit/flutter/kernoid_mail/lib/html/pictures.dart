// SPDX-License-Identifier: MIT
// The pictures of a mail. A few bytes may describe a picture of any size: how large it is is read before it is decoded.
import 'dart:async';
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

/// A picture that is not shown for its size, or because the others of the mail left no room for it.
class PictureTooLarge implements Exception {
  const PictureTooLarge();

  @override
  String toString() => 'the picture is too large to show';
}

/// What the pictures of one mail share: the pixels they may keep, and that they are decoded one after the other.
class PictureRoom {
  int _pixels = maxMailPixels;
  final _taken = <MailPicture, int>{};
  Future<void> _last = Future.value();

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
      final bytes = await _read();
      if (bytes.length > maxPictureBytes) throw const PictureTooLarge();
      return await room.inTurn(() async {
        final buffer = await ui.ImmutableBuffer.fromUint8List(bytes);
        return _Decoded.of(await decode(buffer, getTargetSize: (width, height) => room.take(this, width, height)));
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
  Future<Uint8List> _read() => fetchPicture(uri);

  @override
  bool operator ==(Object other) => other is RemotePicture && other.room == room && other.uri == uri;

  @override
  int get hashCode => Object.hash(room, uri);
}
