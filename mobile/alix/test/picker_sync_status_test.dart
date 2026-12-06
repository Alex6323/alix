// Widget tests for the picker's one-line sync status (lib/picker/
// picker_view.dart): it appears once the app-open cycle's report is
// unread, truncates to one line, opens the report sheet on tap, and clears
// on close. Also covers the paired section's own Sync button and the
// heading it sits beside. Driven through the real PickerScreen with a FakeSyncPort
// injected via PickerScreen.buildSyncPort, so no network and no real
// desktop are needed; RustLib.init() is required for the picker's own
// listing of the real temp root, same as the other picker_screen_*_test.dart
// files.
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/bridge/sync_bridge.dart' as sync_bridge;
import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/server_client.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/sync/sync_models.dart'
    show PairedConflictPush, SyncDeckState, SyncEntryState, SyncRenamedEntry;
import 'package:alix_mobile/sync/sync_port.dart';
import 'package:alix_mobile/sync/sync_sheet.dart';
import 'package:alix_mobile/sync_client.dart' show SyncEntries, SyncEntry;

import 'support/deck_fixture.dart';
import 'support/fake_server_client.dart';
import 'support/fake_sync_port.dart';
import 'support/widget_tree_dump.dart';
import 'support/picker_listing.dart';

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

  const config = ServerConfig(
    host: '127.0.0.1',
    port: 7777,
    token: 'abc',
    rootId: 'root-test0000000000000000000000',
  );

  Future<Directory> pairedRoot(Directory support) async {
    await savePairing(config, support: support);
    final dir = Directory(
      sync_bridge.pairedRootDirFor(support: support.path, rootId: 'root-test0000000000000000000000'),
    );
    dir.createSync(recursive: true);
    return dir;
  }

  // The paired desktop's directory (from pairedRoot) is a second, separate
  // listing alongside the phone's own root, never a replacement for it, so
  // every pumpPaired call also mounts the picker on its own fresh, empty
  // phone-own root.
  Future<void> pumpPaired(
    WidgetTester tester, {
    required Directory root,
    required Directory support,
    required SyncPort port,
    Directory? phoneRoot,
    String? profile,
    bool Function()? until,
  }) async {
    final ownRoot = phoneRoot ?? tempDir('alix-sync-status-phone-');
    await tester.pumpWidget(
      MaterialApp(
        home: PickerScreen(
          key: UniqueKey(),
          root: ownRoot.path,
          supportDir: support,
          currentThemeId: 'dark',
          onSetTheme: (_) async {},
          buildClient: (_) =>
              FakeServerClient(versionReply: minServerVersion, profileReply: profile),
          buildSyncPort: (_, _) => port,
        ),
      ),
    );
    await settlePicker(tester, until: until);
  }

  testWidgets(
    'a cycle that needs no attention shows a brief notice, never a status '
    'line, and the notice opens the report sheet',
    (tester) async {
      final support = tempDir('alix-sync-status-support-');
      final root = await pairedRoot(support);
      final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);
      port.tidyRenamedImpl = (listed) => const [
        SyncRenamedEntry(old: 'A', new_: 'B'),
      ];

      await pumpPaired(tester, root: root, support: support, port: port);

      expect(find.byKey(const Key('sync-status')), findsNothing);
      expect(
        find.descendant(
          of: find.byKey(const Key('sync-notice')),
          matching: find.text('Synced: 1 renamed'),
        ),
        findsOneWidget,
      );

      await tester.tap(find.text('Details'));
      await tester.pumpAndSettle();
      expect(find.byType(SyncReportSheet), findsOneWidget);
    },
  );

  testWidgets('the sync notice leaves by itself after four seconds', (tester) async {
    final support = tempDir('alix-sync-status-brief-support-');
    final root = await pairedRoot(support);
    final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);
    port.tidyRenamedImpl = (listed) => const [
      SyncRenamedEntry(old: 'A', new_: 'B'),
    ];
    await pumpPaired(tester, root: root, support: support, port: port);
    final notice = find.byKey(const Key('sync-notice'));
    expect(notice, findsOneWidget, reason: 'the notice shows after the cycle');

    await tester.pump(const Duration(milliseconds: 4100));
    await tester.pumpAndSettle();
    expect(notice, findsNothing, reason: 'the notice is gone after four seconds');
  });

  testWidgets(
    'a cycle that needs attention leaves a one-line status that truncates '
    'and opens the report sheet on tap',
    (tester) async {
      final support = tempDir('alix-sync-status-attention-support-');
      final root = await pairedRoot(support);
      final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);
      port.pairedOrphansImpl = (listed) => const ['Gone'];

      await pumpPaired(tester, root: root, support: support, port: port);

      expect(find.byKey(const Key('sync-notice')), findsNothing);
      expect(find.text('Synced: 1 orphaned'), findsOneWidget);
      final statusText = tester.widget<Text>(
        find.descendant(
          of: find.byKey(const Key('sync-status')),
          matching: find.byType(Text),
        ),
      );
      expect(statusText.maxLines, 1);
      expect(statusText.overflow, TextOverflow.ellipsis);
      await expectWidgetTree(
        tester,
        'picker_sync_status_row',
        root: find.byKey(const Key('sync-status')),
      );

      await tester.tap(find.byKey(const Key('sync-status')));
      await tester.pumpAndSettle();
      expect(find.byType(SyncReportSheet), findsOneWidget);
    },
  );

  testWidgets('no pairing means no status line and a dimmed Sync', (
    tester,
  ) async {
    final root = tempDir('alix-sync-status-unpaired-');
    final support = tempDir('alix-sync-status-unpaired-support-');
    await tester.pumpWidget(
      MaterialApp(
        home: PickerScreen(
          key: UniqueKey(),
          root: root.path,
          supportDir: support,
          currentThemeId: 'dark',
          onSetTheme: (_) async {},
        ),
      ),
    );
    await settlePicker(tester);

    expect(find.byKey(const Key('sync-status')), findsNothing);
    expect(
      tester.widget<InkWell>(find.byKey(const Key('bar-sync'))).onTap,
      isNull,
      reason: 'Sync keeps its slot and cannot be tapped',
    );
  });

  testWidgets(
    "the paired section's one Sync button runs a second cycle over the "
    'whole desktop root',
    (tester) async {
      final support = tempDir('alix-sync-status-row-support-');
      final root = await pairedRoot(support);
      writeTestDeck('${root.path}/deck.md', '---\ntitle: Deck\n---\n## q\na\n');
      final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);
      port.entriesImpl = () async => const SyncEntries(
        rootId: 'root-test0000000000000000000000',
        entries: [
          SyncEntry(
            name: 'deck.md',
            kind: 'deck',
            members: 1,
            unpackedBytes: 10,
            fingerprint: '0000000000002',
            leftOut: [],
          ),
        ],
      );

      await pumpPaired(
        tester,
        root: root,
        support: support,
        port: port,
        until: () => find.byKey(const Key('bar-sync')).evaluate().isNotEmpty,
      );
      expect(port.entriesCalls.length, 1);
      expect(
        port.pullCalls,
        isEmpty,
        reason: 'the launch cycle pulls only entries on the phone',
      );
      expect(
        tester.widget<InkWell>(find.byKey(const Key('bar-sync'))).onTap,
        isNotNull,
      );

      // A real entries() match now runs a real pull attempt (staging dir,
      // zip target), real dart:io the fake test zone never services on its
      // own; same gotcha as the never-pulled-entry pull below.
      await tester.runAsync(() async {
        await tester.tap(find.byKey(const Key('bar-sync')));
        final deadline = DateTime.now().add(const Duration(seconds: 2));
        while (port.pullCalls.isEmpty && DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 5));
        }
        await tester.pumpAndSettle();
      });

      expect(port.entriesCalls.length, 2);
      expect(
        port.pullCalls,
        ['deck.md'],
        reason: 'SYNC pulls every listed entry',
      );
      // The cycle the button starts names no entry: it covers the root, so
      // no row carries a sync action of its own.
      expect(find.byIcon(Icons.delete_outline), findsNothing);
    },
  );

  testWidgets(
    "the phone's own decks and the paired desktop's stay two lists: both "
    "show, the desktop one under its own heading, which carries the "
    'section\'s one Sync',
    (tester) async {
      final support = tempDir('alix-sync-two-lists-support-');
      final phoneRoot = tempDir('alix-sync-two-lists-phone-');
      writeTestDeck(
        '${phoneRoot.path}/local.md',
        '---\ntitle: Local Deck\n---\n## q\na\n',
      );
      final root = await pairedRoot(support);
      writeTestDeck(
        '${root.path}/remote.md',
        '---\ntitle: Remote Deck\n---\n## q\na\n',
      );
      final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);

      await pumpPaired(
        tester,
        root: root,
        support: support,
        port: port,
        phoneRoot: phoneRoot,
        until: () => find.text('Remote Deck').evaluate().isNotEmpty,
      );

      expect(find.text('Local Deck'), findsOneWidget);
      expect(find.text('Remote Deck'), findsOneWidget);
      expect(find.text('127.0.0.1:7777'), findsOneWidget);
      // The desktop's heading carries the one Sync for everything beneath
      // it; no row carries an action of its own.
      expect(find.byKey(const Key('bar-sync')), findsOneWidget);
      expect(find.byIcon(Icons.delete_outline), findsNothing);
    },
  );

  testWidgets(
    "the paired heading names the desktop's launch profile, and falls back "
    'to the address it dialled',
    (tester) async {
      for (final (profile, expected) in <(String?, String)>[
        ('study', 'STUDY'),
        (null, '127.0.0.1:7777'),
      ]) {
        final support = tempDir('alix-sync-profile-support-');
        final root = await pairedRoot(support);
        writeTestDeck(
          '${root.path}/remote.md',
          '---\ntitle: Remote Deck\n---\n## q\na\n',
        );
        final port = FakeSyncPort(
          rootId: 'root-test0000000000000000000000',
          rootDir: root.path,
        );

        await pumpPaired(
          tester,
          root: root,
          support: support,
          port: port,
          profile: profile,
          until: () => find.text('Remote Deck').evaluate().isNotEmpty,
        );

        expect(
          find.text(expected),
          findsOneWidget,
          reason: 'heading for profile ${profile ?? "(none)"}',
        );
      }
    },
  );

  testWidgets(
    "a desktop entry the phone has never pulled shows below the phone's "
    'own entries with its name and size, and tapping it pulls it',
    (tester) async {
      final support = tempDir('alix-sync-available-support-');
      final root = await pairedRoot(support);
      final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);
      port.entriesImpl = () async => const SyncEntries(
        rootId: 'root-test0000000000000000000000',
        entries: [
          SyncEntry(
            name: 'Biology',
            kind: 'workspace',
            members: 3,
            unpackedBytes: 2048,
            fingerprint: '0000000000002',
            leftOut: [],
          ),
        ],
      );

      await pumpPaired(tester, root: root, support: support, port: port);

      expect(find.text('Biology'), findsOneWidget);
      expect(find.text('2.0 KB'), findsOneWidget);

      // The pull writes real files (a staging directory, the zip target)
      // before FakeSyncPort.pull is ever reached; the fake test zone never
      // services that dart:io I/O on its own, so this needs runAsync, same
      // as review_screen_sync_push_test.dart's summary push.
      await tester.runAsync(() async {
        await tester.tap(find.text('Biology'));
        final deadline = DateTime.now().add(const Duration(seconds: 2));
        while (port.pullCalls.isEmpty && DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 5));
        }
        await tester.pumpAndSettle();
      });

      expect(port.pullCalls, ['Biology']);
    },
  );

  testWidgets(
    'a conflicted paired deck opens the conflict choice, never a review '
    'session',
    (tester) async {
      final support = tempDir('alix-sync-conflict-gate-support-');
      final root = await pairedRoot(support);
      writeTestDeck('${root.path}/deck.md', '---\ntitle: Deck\n---\n## q\na\n');
      final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);
      port.pairedEntriesImpl = () => const [
        SyncEntryState(
          entry: 'deck.md',
          kind: 'deck',
          fingerprint: '0000000000001',
          decks: [
            SyncDeckState(
              deckId: 'deck-1',
              path: 'deck.md',
              unpushed: false,
              conflict: PairedConflictPush(desktopRevision: 2),
            ),
          ],
        ),
      ];

      await pumpPaired(
        tester,
        root: root,
        support: support,
        port: port,
        until: () => find.text('Deck').evaluate().isNotEmpty,
      );

      await tester.tap(find.text('Deck'));
      await tester.pumpAndSettle();

      expect(find.byType(ReviewScreen), findsNothing);
      expect(find.byType(SyncReportSheet), findsOneWidget);
    },
  );

  testWidgets(
    'a pairedEntries failure never crashes the report sheet: it opens with '
    'the sync error and no conflicts',
    (tester) async {
      final support = tempDir('alix-sync-pairedentries-fail-support-');
      final root = await pairedRoot(support);
      final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);
      port.pairedEntriesImpl = () => throw Exception('state file corrupt');

      await pumpPaired(tester, root: root, support: support, port: port);
      expect(tester.takeException(), isNull);

      await tester.tap(find.byKey(const Key('sync-status')));
      await tester.pumpAndSettle();

      expect(find.byType(SyncReportSheet), findsOneWidget);
      expect(
        find.descendant(
          of: find.byType(SyncReportSheet),
          matching: find.text('Sync failed. Try again.'),
        ),
        findsOneWidget,
      );
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets(
    'a startup recovery failure on the paired folder never crashes the '
    'picker: it shows as an unread report instead',
    (tester) async {
      final support = tempDir('alix-sync-recover-fail-support-');
      const config = ServerConfig(
        host: '127.0.0.1',
        port: 7777,
        token: 'abc',
        rootId: 'root-brken000000000000000000000',
      );
      await savePairing(config, support: support);
      final pairedDir = sync_bridge.pairedRootDirFor(
        support: support.path,
        rootId: 'root-brken000000000000000000000',
      );
      // A regular file sits where the paired root must be a directory:
      // pairedRecoverFor's create_dir_all/rollback cannot succeed over it,
      // reproducing a real recovery failure rather than a mocked one.
      Directory(pairedDir).parent.createSync(recursive: true);
      File(pairedDir).writeAsStringSync('not a directory');
      final port = FakeSyncPort(rootId: 'root-brken000000000000000000000', rootDir: pairedDir);

      final phoneRoot = tempDir('alix-sync-recover-fail-phone-');
      await tester.pumpWidget(
        MaterialApp(
          home: PickerScreen(
            key: UniqueKey(),
            root: phoneRoot.path,
            supportDir: support,
            currentThemeId: 'dark',
            onSetTheme: (_) async {},
            buildClient: (_) => FakeServerClient(),
            buildSyncPort: (_, _) => port,
          ),
        ),
      );
      await settlePicker(tester);
      expect(tester.takeException(), isNull);

      await tester.tap(find.byKey(const Key('sync-status')));
      await tester.pumpAndSettle();

      expect(find.byType(SyncReportSheet), findsOneWidget);
      expect(
        find.descendant(
          of: find.byType(SyncReportSheet),
          matching: find.textContaining('could not prepare the paired folder'),
        ),
        findsOneWidget,
      );
    },
  );

  testWidgets(
    're-pairing the active root with a fresh token rebuilds its sync port '
    'without an app restart',
    (tester) async {
      final support = tempDir('alix-sync-repair-support-');
      final phoneRoot = tempDir('alix-sync-repair-phone-');
      const oldConfig = ServerConfig(
        host: '127.0.0.1',
        port: 7777,
        token: 'old-token',
        rootId: 'root-test0000000000000000000000',
      );
      await savePairing(oldConfig, support: support);
      final pairedDir = Directory(
        sync_bridge.pairedRootDirFor(
          support: support.path,
          rootId: 'root-test0000000000000000000000',
        ),
      )..createSync(recursive: true);
      writeTestDeck(
        '${pairedDir.path}/deck.md',
        '---\ntitle: Deck\n---\n## q\na\n',
      );
      final oldPort = FakeSyncPort(
        rootId: 'root-test0000000000000000000000',
        rootDir: pairedDir.path,
      );
      final freshPort = FakeSyncPort(
        rootId: 'root-test0000000000000000000000',
        rootDir: pairedDir.path,
      );
      final builtTokens = <String>[];

      await tester.pumpWidget(
        MaterialApp(
          home: PickerScreen(
            root: phoneRoot.path,
            supportDir: support,
            currentThemeId: 'dark',
            onSetTheme: (_) async {},
            buildClient: (_) => FakeServerClient(
              versionReply: minServerVersion,
              rootIdReply: 'root-test0000000000000000000000',
            ),
            buildSyncPort: (config, _) {
              builtTokens.add(config.token);
              return config.token == 'fresh-token' ? freshPort : oldPort;
            },
          ),
        ),
      );
      await settlePicker(tester);
      expect(builtTokens, ['old-token']);

      await tester.tap(find.byKey(const Key('picker-menu')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Settings'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Connected devices'));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const ValueKey('pairing-url-field')),
        'http://127.0.0.1:7777/?token=fresh-token',
      );
      await tester.tap(find.text('Pair'));
      await tester.pumpAndSettle();

      expect(readActivePairing(support)?.token, 'fresh-token');
      expect(
        builtTokens,
        ['old-token', 'fresh-token'],
        reason: 'the successful re-pair must stop using the expired client',
      );
    },
  );

  testWidgets(
    'a paired-state read failure while opening a deck is handled instead '
    'of becoming an unhandled widget error',
    (tester) async {
      final support = tempDir('alix-sync-open-state-fail-support-');
      final root = await pairedRoot(support);
      writeTestDeck('${root.path}/deck.md', '---\ntitle: Deck\n---\n## q\na\n');
      final port = FakeSyncPort(rootId: 'root-test0000000000000000000000', rootDir: root.path);
      port.pairedEntriesImpl = () => throw Exception('state file corrupt');

      await pumpPaired(
        tester,
        root: root,
        support: support,
        port: port,
        until: () => find.text('Deck').evaluate().isNotEmpty,
      );
      expect(tester.takeException(), isNull);

      await tester.tap(find.text('Deck'));
      await tester.pump();

      expect(
        tester.takeException(),
        isNull,
        reason: 'conflict gating must not leak a bridge error into InkWell',
      );
      expect(find.byType(ReviewScreen), findsNothing);
    },
  );
}
