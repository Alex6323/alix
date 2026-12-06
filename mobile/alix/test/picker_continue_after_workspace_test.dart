import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/bridge/picker_bridge.dart';
import 'package:alix_mobile/bridge/sync_bridge.dart' as sync_bridge;
import 'package:alix_mobile/picker/picker_widgets.dart' show PickerDeckRow;
import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/server_client.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/sync_client.dart' show SyncEntries;

import 'support/deck_fixture.dart';
import 'support/fake_server_client.dart';
import 'support/fake_sync_port.dart';
import 'support/picker_listing.dart';

const _rootId = 'root-test0000000000000000000000';

/// 301000 is the core's introduction cooldown plus a second, so a session
/// opened then quizzes the introduced card.
final _betaIntroduced = BigInt.from(1000);
final _alphaIntroduced = BigInt.from(2000);
final _betaReviewed = BigInt.from(2000 + 301000);

void _workspace(String root, String dir, String title) {
  Directory('$root/$dir/decks').createSync(recursive: true);
  File('$root/$dir/alix.toml').writeAsStringSync('title = "$title"\n');
  writeTestDeck(
    '$root/$dir/decks/$dir.md',
    '---\ntitle: Deck $title\n---\n## q\na\n<!-- id: card-${dir}q -->\n',
  );
}

void _introduce(String root, String dir, BigInt at) {
  final session = ReviewSession.open(
    deckPath: '$root/$dir/decks/$dir.md',
    rootDir: root,
    nowMs: at,
  );
  var state = session.state();
  while (state.introducing) {
    state = session.introduce(nowMs: at);
  }
}

List<String> _marked(WidgetTester tester) => [
  for (final row in tester.widgetList<PickerDeckRow>(
    find.byType(PickerDeckRow),
  ))
    if (row.isLast) row.entry.title,
];

void main() {
  setUp(answerPathProvider);
  setUpAll(() async => RustLib.init());

  Directory tempDir(String prefix) {
    final dir = Directory.systemTemp.createTempSync(prefix);
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  for (final paired in [false, true]) {
    final label = paired ? 'a paired desktop\'s list' : 'the phone\'s own list';
    testWidgets('law: after a review inside a workspace the main list marks '
        'that workspace for Continue ($label)', (tester) async {
      final support = tempDir('alix-continue-support-');
      final own = tempDir('alix-continue-phone-');
      final String listed;
      FakeSyncPort? port;
      if (paired) {
        const config = ServerConfig(
          host: '127.0.0.1',
          port: 7777,
          token: 'abc',
          rootId: _rootId,
        );
        await savePairing(config, support: support);
        listed = (Directory(
          sync_bridge.pairedRootDirFor(support: support.path, rootId: _rootId),
        )..createSync(recursive: true)).path;
        port = FakeSyncPort(rootId: _rootId, rootDir: listed)
          ..entriesImpl = () async =>
              const SyncEntries(rootId: _rootId, entries: []);
      } else {
        listed = own.path;
      }
      _workspace(listed, 'alpha', 'Alpha');
      _workspace(listed, 'beta', 'Beta');
      _introduce(listed, 'beta', _betaIntroduced);
      _introduce(listed, 'alpha', _alphaIntroduced);

      await tester.pumpWidget(
        MaterialApp(
          home: PickerScreen(
            key: UniqueKey(),
            root: own.path,
            supportDir: support,
            currentThemeId: 'dark',
            onSetTheme: (_) async {},
            buildClient: (_) =>
                FakeServerClient(versionReply: minServerVersion),
            buildSyncPort: (_, _) => port!,
          ),
        ),
      );
      await settlePicker(
        tester,
        until: () => find.text('Beta').evaluate().isNotEmpty,
      );
      expect(
        _marked(tester),
        ['Alpha'],
        reason: '$label, before: Alpha holds the later activity',
      );

      await tester.tap(find.text('Beta'));
      await settlePicker(
        tester,
        until: () => find.text('Deck Beta').evaluate().isNotEmpty,
      );
      ReviewSession.open(
        deckPath: '$listed/beta/decks/beta.md',
        rootDir: listed,
        nowMs: _betaReviewed,
      ).grade(grade: Grade.pass, nowMs: _betaReviewed);
      final fresh = await tester.runAsync(
        () => const PickerBridge().listRoot(listed, profile: false),
      );
      final activity = {
        for (final entry in fresh!.entries) entry.title: entry.lastActivityMs,
      };
      expect(
        activity['Beta']! > activity['Alpha']!,
        isTrue,
        reason: '$label, control: a fresh listing ranks Beta later, $activity',
      );

      await tester.tap(find.byType(BackButton));
      await settlePicker(
        tester,
        until: () => find.byType(BackButton).evaluate().isEmpty,
      );
      await settlePicker(tester);
      expect(
        _marked(tester),
        ['Beta'],
        reason: '$label, back on the main list: Beta was reviewed last, '
            'fresh listing $activity',
      );
    });
  }
}
