// SPDX-License-Identifier: MIT
// Loads the pictures of a mail from the internet, once its reader asked for them. Whoever wrote the mail chose the
// addresses: they lead to the internet only, never into the network the device is in, and always over TLS.
import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'pictures.dart';

const _maxRedirects = 5;
const _timeLimit = Duration(seconds: 30);

/// A server that is not there, or says nothing, does not keep the others waiting for as long as a picture may take.
const _connectLimit = Duration(seconds: 6);
const _answerLimit = Duration(seconds: 10);

/// A picture that is not loaded for where it lies.
class PictureRefused implements Exception {
  const PictureRefused(this.reason);

  final String reason;

  @override
  String toString() => 'the picture was not loaded: $reason';
}

/// The addresses of a name.
typedef Lookup = Future<List<InternetAddress>> Function(String host);

/// An answer to one request: a picture, or where it is instead.
typedef Answer = ({int status, String? location, Stream<List<int>> body});

/// Asks for one address, following nothing.
typedef Ask = Future<Answer> Function(Uri uri);

/// The picture at `uri`: `read` hears of every piece that arrives and may refuse more; when `stop` ends, so does this.
Future<Uint8List> fetchPicture(Uri uri, {required void Function(int bytes) read, required Future<void> stop}) async {
  final client = pictureClient();
  try {
    final picture = followPicture(uri, read: read, (uri) async {
      final request = await client.getUrl(uri).timeout(_connectLimit);
      request.followRedirects = false;
      final response = await request.close().timeout(_answerLimit);
      return (
        status: response.statusCode,
        location: response.headers.value(HttpHeaders.locationHeader),
        body: response as Stream<List<int>>,
      );
    });
    // Closing the client ends what is on its way, but not that a name is looked up.
    final stopped = stop.then<Uint8List>((_) => throw const PictureRefused('the mail was closed'));
    return await Future.any([picture, stopped]).timeout(_timeLimit);
  } finally {
    client.close(force: true);
  }
}

/// Follows `uri` to its picture; every address on the way has to be one of the internet's over TLS.
Future<Uint8List> followPicture(Uri uri, Ask ask, {void Function(int bytes)? read}) async {
  var next = uri;
  for (var hops = 0; hops <= _maxRedirects; hops++) {
    checkAddress(next);
    final (:status, :location, :body) = await ask(next);
    if (const {301, 302, 303, 307, 308}.contains(status) && location != null) {
      next = next.resolve(location);
      continue;
    }
    if (status != HttpStatus.ok) throw HttpException('status $status');
    final bytes = BytesBuilder(copy: false);
    await for (final chunk in body) {
      bytes.add(chunk);
      read?.call(chunk.length);
      if (bytes.length > maxPictureBytes) throw const PictureTooLarge();
    }
    return bytes.takeBytes();
  }
  throw const PictureRefused('it was moved too often');
}

/// Refuses what is seen to lead elsewhere before anything is asked.
void checkAddress(Uri uri) {
  if (!uri.isScheme('https')) throw const PictureRefused('its address is not one of https');
  if (uri.userInfo.isNotEmpty) throw const PictureRefused('its address names a user');
  final host = uri.host.toLowerCase();
  if (InternetAddress.tryParse(host) case final address?) {
    if (!isPublic(address)) throw const PictureRefused('it does not lie on the internet');
    return;
  }
  final name = host.endsWith('.') ? host.substring(0, host.length - 1) : host;
  // A name without a dot, and those of RFC 6761, 6762, 8375 and 9476, mean something only where the device is.
  const inside = ['.localhost', '.local', '.internal', '.home.arpa', '.lan', '.alt', '.onion'];
  if (!name.contains('.') || inside.any(name.endsWith)) {
    throw const PictureRefused('it does not lie on the internet');
  }
}

/// A client that connects only to addresses of the internet. The address that was checked is the one connected to: a
/// name cannot mean another in between. Behind a proxy it is the proxy that looks up names.
HttpClient pictureClient({Lookup lookup = InternetAddress.lookup}) => HttpClient()
  ..connectionTimeout = const Duration(seconds: 15)
  ..connectionFactory = (uri, proxyHost, proxyPort) async {
    if (proxyHost != null) return Socket.startConnect(proxyHost, proxyPort!);
    final addresses = await lookup(uri.host);
    // One of them within is reason enough to trust none.
    if (addresses.isEmpty || !addresses.every(isPublic)) {
      throw const PictureRefused('it does not lie on the internet');
    }
    Socket? open;
    Future<Socket> connect() async {
      Object? failure;
      for (final address in addresses.take(4)) {
        try {
          final socket = open = await Socket.connect(address, uri.port, timeout: const Duration(seconds: 2));
          // The certificate has to be the name's.
          return await SecureSocket.secure(socket, host: uri.host);
        } on SocketException catch (error) {
          failure = error;
        }
      }
      throw failure!;
    }

    return ConnectionTask.fromSocket(connect(), () => open?.destroy());
  };

/// Whether an address is one of the internet's: not of this device, its network, or set aside (RFC 6890).
bool isPublic(InternetAddress address) {
  final raw = address.rawAddress;
  if (raw.length == 4) return _isPublic4(raw);
  bool begins(List<int> prefix) {
    for (var i = 0; i < prefix.length; i++) {
      if (raw[i] != prefix[i]) return false;
    }
    return true;
  }

  // Addresses of IPv4 in those of IPv6: mapped, and as networks without IPv4 translate them (NAT64, 6to4).
  if (begins(const [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF])) return _isPublic4(raw.sublist(12));
  if (begins(const [0, 0x64, 0xFF, 0x9B, 0, 0, 0, 0, 0, 0, 0, 0])) return _isPublic4(raw.sublist(12));
  if (begins(const [0x20, 0x02])) return _isPublic4(raw.sublist(2, 6));
  // Only 2000::/3 is given out; of it, not the protocols' own 2001::/23 and the documentation's.
  if (raw[0] & 0xE0 != 0x20) return false;
  if (begins(const [0x20, 0x01]) && raw[2] < 2) return false;
  return !begins(const [0x20, 0x01, 0x0D, 0xB8]) && !(begins(const [0x3F, 0xFF]) && raw[2] < 0x10);
}

bool _isPublic4(List<int> raw) => switch (raw) {
  [0 || 10 || 127, ...] => false,
  [100, final b, ...] when b >= 64 && b < 128 => false,
  [169, 254, ...] => false,
  [172, final b, ...] when b >= 16 && b < 32 => false,
  [192, 0, 0 || 2, _] => false,
  [192, 88, 99, _] => false,
  [192, 168, ...] => false,
  [198, 18 || 19, ...] => false,
  [198, 51, 100, _] => false,
  [203, 0, 113, _] => false,
  [final a, ...] => a < 224,
  _ => false,
};
