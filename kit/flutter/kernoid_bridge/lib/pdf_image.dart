// SPDX-License-Identifier: MIT
import 'dart:ffi';
import 'dart:typed_data';

import 'src/rust/api/pdf.dart';

/// The pixels of a page, where Rust has drawn them.
extension PdfPixels on PdfPicture {
  /// Red, green, blue and alpha, a byte each, line by line from the top. Not a copy: gone with [PdfPicture.dispose].
  Uint8List get pixels => Pointer<Uint8>.fromAddress(address).asTypedList(width * height * 4);
}
