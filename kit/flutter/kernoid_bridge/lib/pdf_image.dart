// SPDX-License-Identifier: MIT
import 'dart:ffi';
import 'dart:ui';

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
