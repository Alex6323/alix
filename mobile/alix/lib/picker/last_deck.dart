import 'dart:convert';
import 'dart:io';

/// The deck the last session was started on, with the screen it was started
/// from: [dir] and [title] are null for the root screen.
class LastDeck {
  const LastDeck({
    required this.root,
    required this.dir,
    required this.title,
    required this.deckPath,
    required this.paired,
    required this.workspaceSheet,
  });

  final String root;
  final String? dir;
  final String? title;
  final String deckPath;
  final bool paired;
  final bool workspaceSheet;

  static const _version = 1;
  static const _keys = {
    'version',
    'root',
    'dir',
    'title',
    'deck_path',
    'paired',
    'workspace_sheet',
  };

  static File _file(Directory support) =>
      File('${support.path}/last-deck.json');

  /// An unreadable file remembers nothing.
  static LastDeck? load(Directory support) {
    try {
      final json =
          jsonDecode(_file(support).readAsStringSync()) as Map<String, dynamic>;
      if (json.length != _keys.length ||
          !json.keys.every(_keys.contains) ||
          json['version'] != _version) {
        return null;
      }
      return LastDeck(
        root: json['root'] as String,
        dir: json['dir'] as String?,
        title: json['title'] as String?,
        deckPath: json['deck_path'] as String,
        paired: json['paired'] as bool,
        workspaceSheet: json['workspace_sheet'] as bool,
      );
    } on Object {
      return null;
    }
  }

  void save(Directory support) {
    final file = _file(support);
    final tmp = File('${file.path}.tmp');
    tmp.writeAsStringSync(
      jsonEncode({
        'version': _version,
        'root': root,
        'dir': dir,
        'title': title,
        'deck_path': deckPath,
        'paired': paired,
        'workspace_sheet': workspaceSheet,
      }),
      flush: true,
    );
    tmp.renameSync(file.path);
  }
}
