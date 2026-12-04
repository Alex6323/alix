import 'package:flutter/widgets.dart';

/// One bottom sheet at a time for a screen: a second open is ignored while
/// the first is up, and [close] takes the open one down.
class SheetGuard {
  int _opens = 0;
  int? _open;

  bool get isOpen => _open != null;

  Future<void> show(Future<void> Function() open) async {
    if (_open != null) return;
    final mine = ++_opens;
    _open = mine;
    await open();
    if (_open == mine) _open = null;
  }

  void close(BuildContext context) {
    if (_open == null) return;
    _open = null;
    Navigator.of(context).pop();
  }
}
