// SPDX-License-Identifier: MIT
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'dart:ui' hide Size;

import 'src/one_at_a_time.dart';
import 'src/rust/api/pdf.dart';

/// A drawn page for the engine.
extension PdfPictureImage on PdfPicture {
  /// The picture as an image, which the caller disposes of. The pixels are Rust's: they lie in the memory of this
  /// picture from the moment it is drawn until it is disposed of, and nobody writes to them again. Here they are read
  /// where they lie; the picture is disposed of before this returns, also if it fails, and is of no use after that. So
  /// no view of its memory outlives it – the only one there is does not leave this function.
  Future<Image> toImage() async {
    try {
      final (width, height) = (this.width, this.height);
      final pixels = Pointer<Uint8>.fromAddress(address).asTypedList(width * height * 4);
      final buffer = await ImmutableBuffer.fromUint8List(pixels);
      ImageDescriptor? descriptor;
      Codec? codec;
      try {
        descriptor = ImageDescriptor.raw(buffer, width: width, height: height, pixelFormat: PixelFormat.rgba8888);
        codec = await descriptor.instantiateCodec();
        return (await codec.getNextFrame()).image;
      } finally {
        codec?.dispose();
        descriptor?.dispose();
        buffer.dispose();
      }
    } finally {
      dispose();
    }
  }
}

/// To be called before the first page is drawn: has glibc, on Linux, give large pieces of memory back as soon as they are
/// free. By itself it raises the size from which it does so to that of the largest piece freed so far, up to 32 MB, and
/// then keeps more than 1 GB after paging through many files, which `malloc_trim` does not get back from its threads'
/// arenas either.
void returnLargeMemoryAtOnce() {
  if (!Platform.isLinux || !DynamicLibrary.process().providesSymbol('mallopt')) return;
  const mmapThreshold = -3;
  DynamicLibrary.process().lookupFunction<Int Function(Int, Int), int Function(int, int)>('mallopt')(
    mmapThreshold,
    1 << 20,
  );
}

/// Gives the system back what was freed after drawing pages, beside the isolate that asks: macOS otherwise keeps it for some
/// minutes, and glibc keeps small pieces until it needs them, more than 1 GB after a page that took as much as it may.
/// Neither musl nor Android has `malloc_trim`.
Future<void> returnFreedMemory() => _returning();

final _returning = OneAtATime(() async {
  if (Platform.isMacOS) {
    await Isolate.run(() {
      DynamicLibrary.process().lookupFunction<Size Function(Pointer<Void>, Size), int Function(Pointer<Void>, int)>(
        'malloc_zone_pressure_relief',
      )(nullptr, 0);
    });
  } else if (Platform.isLinux && DynamicLibrary.process().providesSymbol('malloc_trim')) {
    await Isolate.run(() {
      DynamicLibrary.process().lookupFunction<Int Function(Size), int Function(int)>('malloc_trim')(0);
    });
  }
});
