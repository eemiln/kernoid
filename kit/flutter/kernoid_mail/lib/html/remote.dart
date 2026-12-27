// SPDX-License-Identifier: MIT
// Loads the pictures of a mail from the internet, once its reader asked for them.
import 'dart:io';
import 'dart:typed_data';

import 'pictures.dart';

/// The picture at `uri`.
Future<Uint8List> fetchPicture(Uri uri) async {
  final client = HttpClient();
  try {
    final response = await (await client.getUrl(uri)).close();
    if (response.statusCode != HttpStatus.ok) throw HttpException('status ${response.statusCode}');
    final bytes = BytesBuilder(copy: false);
    await for (final chunk in response) {
      bytes.add(chunk);
      if (bytes.length > maxPictureBytes) throw const PictureTooLarge();
    }
    return bytes.takeBytes();
  } finally {
    client.close(force: true);
  }
}
