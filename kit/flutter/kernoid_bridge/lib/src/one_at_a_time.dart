// SPDX-License-Identifier: MIT

/// Work that never runs twice at once. Whoever asks while it runs gets it done once more afterwards, all together.
class OneAtATime {
  OneAtATime(this._work);

  final Future<void> Function() _work;
  Future<void>? _running;
  var _asked = false;

  Future<void> call() {
    _asked = true;
    return _running ??= _run().whenComplete(() => _running = null);
  }

  Future<void> _run() async {
    while (_asked) {
      _asked = false;
      await _work();
    }
  }
}
