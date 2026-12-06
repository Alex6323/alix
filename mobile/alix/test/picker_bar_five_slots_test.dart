import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/bridge/sync_bridge.dart' as sync_bridge;
import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/server_client.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/sync_client.dart' show SyncEntries, SyncEntry;
import 'package:alix_mobile/theme.dart';

import 'support/deck_fixture.dart';
import 'support/fake_server_client.dart';
import 'support/fake_sync_port.dart';
import 'support/picker_listing.dart';

const _rootId = 'root-test0000000000000000000000';

PickerEntry _entry(String title, {int? at}) => PickerEntry(
  title: title,
  path: '/d/$title',
  isWorkspace: false,
  canSetDeadline: false,
  due: true,
  canRecognize: true,
  isTrace: false,
  mastered: false,
  examDue: false,
  examable: false,
  locked: false,
  progressError: false,
  indent: 0,
  tree: '',
  lastActivityMs: at,
  continuable: true,
);

/// The bar as drawn, left to right: each slot's key and whether it can be
/// tapped.
List<(String, bool)> _slots(WidgetTester tester) {
  final found = [
    for (final key in const [
      'bar-search',
      'bar-desktop',
      'bar-workspace',
      'bar-continue',
      'bar-sync',
      'bar-new',
    ])
      if (find.byKey(Key(key)).evaluate().isNotEmpty)
        (
          key,
          tester.widget<InkWell>(find.byKey(Key(key))).onTap != null,
          tester.getRect(find.byKey(Key(key))).left,
        ),
  ]..sort((a, b) => a.$3.compareTo(b.$3));
  return [for (final (key, live, _) in found) (key, live)];
}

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

  testWidgets('law: the list\'s bar has five fixed slots with Continue in the '
      'centre, and a glyph that cannot be used is dimmed in its slot', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    addTearDown(tester.view.reset);
    final studied = [_entry('deck', at: 5)];
    Rect? continueAt;
    for (final (name, view, expected) in [
      (
        'the main list, paired',
        PickerView(
          entries: studied,
          deadline: null,
          isRoot: true,
          onOpenEntry: (_) {},
          onAddTutorial: () {},
          onOpenSearch: () {},
          onSwitchDesktop: () {},
          onSync: () {},
          onNew: () {},
          newEnabled: true,
          onOpenLast: (entry, {required paired, hitRoot}) {},
        ),
        [
          ('bar-search', true),
          ('bar-desktop', true),
          ('bar-continue', true),
          ('bar-sync', true),
          ('bar-new', true),
        ],
      ),
      (
        'the main list, no desktop paired and nothing studied',
        PickerView(
          entries: [_entry('deck')],
          deadline: null,
          isRoot: true,
          onOpenEntry: (_) {},
          onAddTutorial: () {},
          onOpenSearch: () {},
          onOpenLast: (entry, {required paired, hitRoot}) {},
        ),
        [
          ('bar-search', true),
          ('bar-desktop', false),
          ('bar-continue', false),
          ('bar-sync', false),
          ('bar-new', false),
        ],
      ),
      (
        'a workspace from the paired desktop',
        PickerView(
          entries: studied,
          deadline: null,
          isRoot: false,
          title: 'Ws',
          leading: const BackButton(),
          onOpenEntry: (_) {},
          onAddTutorial: () {},
          onOpenSearch: () {},
          onWorkspaceSheet: () {},
          onSync: () {},
          onNew: () {},
          newEnabled: true,
          onOpenLast: (entry, {required paired, hitRoot}) {},
        ),
        [
          ('bar-search', true),
          ('bar-workspace', true),
          ('bar-continue', true),
          ('bar-sync', true),
          ('bar-new', true),
        ],
      ),
      (
        'a workspace of the phone\'s own, while a sync runs elsewhere',
        PickerView(
          entries: studied,
          deadline: null,
          isRoot: false,
          title: 'Ws',
          leading: const BackButton(),
          onOpenEntry: (_) {},
          onAddTutorial: () {},
          onOpenSearch: () {},
          onWorkspaceSheet: () {},
          onOpenLast: (entry, {required paired, hitRoot}) {},
        ),
        [
          ('bar-search', true),
          ('bar-workspace', true),
          ('bar-continue', true),
          ('bar-sync', false),
          ('bar-new', false),
        ],
      ),
      (
        'a plain folder while a cycle runs',
        PickerView(
          entries: studied,
          deadline: null,
          isRoot: false,
          title: 'Folder',
          leading: const BackButton(),
          onOpenEntry: (_) {},
          onAddTutorial: () {},
          onOpenSearch: () {},
          onSync: () {},
          syncBusy: true,
          onNew: () {},
          onOpenLast: (entry, {required paired, hitRoot}) {},
        ),
        [
          ('bar-search', true),
          ('bar-workspace', false),
          ('bar-continue', true),
          ('bar-sync', false),
          ('bar-new', false),
        ],
      ),
    ]) {
      await tester.pumpWidget(
        MaterialApp(key: ValueKey(name), theme: alixDark(), home: view),
      );
      await tester.pump();
      expect(_slots(tester), expected, reason: '$name: the five slots');
      final at = tester.getRect(find.byKey(const Key('bar-continue')));
      expect(at.center.dx, 180, reason: '$name: Continue $at is on the centre');
      continueAt ??= at;
      expect(at, continueAt, reason: '$name: Continue is where it was before');
    }
  });

  testWidgets('Sync inside a workspace of the paired desktop pulls that '
      'workspace alone', (tester) async {
    const config = ServerConfig(
      host: '127.0.0.1',
      port: 7777,
      token: 'abc',
      rootId: _rootId,
    );
    final support = tempDir('alix-bar-slots-support-');
    await savePairing(config, support: support);
    final root = Directory(
      sync_bridge.pairedRootDirFor(support: support.path, rootId: _rootId),
    )..createSync(recursive: true);
    Directory('${root.path}/ws/decks').createSync(recursive: true);
    File('${root.path}/ws/alix.toml').writeAsStringSync('title = "Ws"\n');
    writeTestDeck('${root.path}/ws/decks/a.md', '---\ntitle: A\n---\n## q\na\n');
    writeTestDeck('${root.path}/other.md', '---\ntitle: Other\n---\n## q\na\n');
    final port = FakeSyncPort(rootId: _rootId, rootDir: root.path);
    port.entriesImpl = () async => const SyncEntries(
      rootId: _rootId,
      entries: [
        SyncEntry(
          name: 'ws',
          kind: 'workspace',
          members: 1,
          unpackedBytes: 10,
          fingerprint: '0000000000002',
          leftOut: [],
        ),
        SyncEntry(
          name: 'other.md',
          kind: 'deck',
          members: 1,
          unpackedBytes: 10,
          fingerprint: '0000000000003',
          leftOut: [],
        ),
      ],
    );
    final own = tempDir('alix-bar-slots-phone-');
    await tester.pumpWidget(
      MaterialApp(
        home: PickerScreen(
          key: UniqueKey(),
          root: own.path,
          supportDir: support,
          currentThemeId: 'dark',
          onSetTheme: (_) async {},
          buildClient: (_) => FakeServerClient(versionReply: minServerVersion),
          buildSyncPort: (_, _) => port,
        ),
      ),
    );
    await settlePicker(
      tester,
      until: () => find.text('Ws').evaluate().isNotEmpty,
    );
    expect(port.pullCalls, isEmpty, reason: 'the launch cycle pulled nothing');

    await tester.tap(find.text('Ws'));
    await settlePicker(
      tester,
      until: () => find.byType(BackButton).evaluate().isNotEmpty,
    );
    final sync = find.byKey(const Key('bar-sync')).hitTestable();
    expect(
      tester.widget<InkWell>(sync).onTap,
      isNotNull,
      reason: 'Sync is live inside the paired workspace',
    );
    await tester.runAsync(() async {
      await tester.tap(sync);
      final deadline = DateTime.now().add(const Duration(seconds: 2));
      while (port.pullCalls.isEmpty && DateTime.now().isBefore(deadline)) {
        await Future<void>.delayed(const Duration(milliseconds: 5));
      }
      await tester.pumpAndSettle();
    });
    expect(port.pullCalls, ['ws'], reason: 'the cycle pulled this workspace alone');
  });
}
