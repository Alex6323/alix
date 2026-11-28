import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/last_deck.dart';

void main() {
  test('the last deck survives a save and a load, and a file that is not '
      'exactly its keys remembers nothing', () {
    final support = Directory.systemTemp.createTempSync('alix-last-deck-');
    addTearDown(() => support.deleteSync(recursive: true));
    final file = File('${support.path}/last-deck.json');

    expect(LastDeck.load(support), isNull, reason: 'no file: nothing');

    const LastDeck(
      root: '/r',
      dir: '/r/ws',
      title: 'Ws',
      deckPath: '/r/ws/decks/m.md',
      paired: true,
      workspaceSheet: true,
    ).save(support);
    final loaded = LastDeck.load(support);
    expect(
      [
        loaded?.root,
        loaded?.dir,
        loaded?.title,
        loaded?.deckPath,
        loaded?.paired,
        loaded?.workspaceSheet,
      ],
      ['/r', '/r/ws', 'Ws', '/r/ws/decks/m.md', true, true],
      reason: 'saved then loaded: every field returns',
    );

    final saved = jsonDecode(file.readAsStringSync()) as Map<String, dynamic>;
    final rows = <(String, Map<String, dynamic>)>[
      ('an extra key', {...saved, 'extra': 1}),
      ('a missing key', {...saved}..remove('paired')),
      ('another version', {...saved, 'version': 2}),
      ('a wrong type', {...saved, 'paired': 'yes'}),
    ];
    for (final (label, json) in rows) {
      file.writeAsStringSync(jsonEncode(json));
      expect(LastDeck.load(support), isNull, reason: '$label: nothing');
    }
    file.writeAsStringSync('not json');
    expect(LastDeck.load(support), isNull, reason: 'not json: nothing');
  });
}
