import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/sync/sync_controller.dart';
import 'package:alix_mobile/sync/sync_models.dart';
import 'package:alix_mobile/sync_client.dart';

import 'support/fake_sync_port.dart';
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

  test('a server member left out of sync stays visible until opened', () async {
    final root = tempDir('alix-aa52400d-left-out-');
    final port = FakeSyncPort(rootId: 'root-a', rootDir: root.path);
    port.entriesImpl = () async => const SyncEntries(
      rootId: 'root-a',
      entries: [
        SyncEntry(
          name: 'Biology',
          kind: 'workspace',
          members: 1,
          unpackedBytes: 10,
          fingerprint: '0000000000001',
          leftOut: ['decks/damaged.md'],
        ),
      ],
    );
    port.pairedEntriesImpl = () => const [
      SyncEntryState(
        entry: 'Biology',
        kind: 'workspace',
        fingerprint: '0000000000001',
        decks: [],
      ),
    ];
    final controller = SyncController(port: port);
    addTearDown(controller.dispose);

    await controller.cycle();

    expect(controller.lastReport?.leftOut, ['Biology/decks/damaged.md']);
    expect(
      controller.takeNotice(),
      isNull,
      reason:
          'the omitted deck never reached the phone and needs a durable '
          'diagnostic rather than an "up to date" notice',
    );
    expect(controller.statusLine, isNotNull);
    expect(controller.reportUnread, isTrue);
  });

  testWidgets(
    'the notice goes with the picker that announced it, so its Details '
    'button never outlives that screen',
    (tester) async {
      final support = tempDir('alix-aa52400d-pop-support-');
      final root = tempDir('alix-aa52400d-pop-root-');
      final port = FakeSyncPort(rootId: 'root-a', rootDir: root.path);
      port.tidyRenamedImpl = (_) => const [
        SyncRenamedEntry(old: 'Before', new_: 'After'),
      ];
      final controller = SyncController(port: port);
      addTearDown(controller.dispose);

      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(
                    builder: (_) => PickerScreen(
                      root: root.path,
                      dir: root.path,
                      title: 'Nested',
                      supportDir: support,
                      syncController: controller,
                      isPairedSubtree: true,
                      isPushedRoute: true,
                    ),
                  ),
                ),
                child: const Text('Open nested picker'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open nested picker'));
      await settlePicker(tester);

      await controller.cycle();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('sync-notice')), findsOneWidget);

      await tester.tap(find.byType(BackButton));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.byKey(const Key('sync-notice')), findsNothing);
    },
  );

  testWidgets(
    'the notice goes when another screen covers the list, so it never sits '
    'over a card',
    (tester) async {
      final support = tempDir('alix-aa52400d-pop-support-');
      final root = tempDir('alix-aa52400d-pop-root-');
      final port = FakeSyncPort(rootId: 'root-a', rootDir: root.path);
      port.tidyRenamedImpl = (_) => const [
        SyncRenamedEntry(old: 'Before', new_: 'After'),
      ];
      final controller = SyncController(port: port);
      addTearDown(controller.dispose);

      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(
                    builder: (_) => PickerScreen(
                      root: root.path,
                      dir: root.path,
                      title: 'Nested',
                      supportDir: support,
                      syncController: controller,
                      isPairedSubtree: true,
                      isPushedRoute: true,
                    ),
                  ),
                ),
                child: const Text('Open nested picker'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open nested picker'));
      await settlePicker(tester);

      await controller.cycle();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('sync-notice')), findsOneWidget);

      tester
          .state<NavigatorState>(find.byType(Navigator))
          .push(
            MaterialPageRoute<void>(
              builder: (_) => const Scaffold(body: Text('a card')),
            ),
          );
      await tester.pumpAndSettle();
      expect(find.text('a card'), findsOneWidget);
      expect(tester.takeException(), isNull);
      expect(find.byKey(const Key('sync-notice')), findsNothing);
    },
  );

  testWidgets(
    'a notice dismissed by opening a deck does not return with the list',
    (tester) async {
      final support = tempDir('alix-3c966cfd-return-support-');
      final root = tempDir('alix-3c966cfd-return-root-');
      final port = FakeSyncPort(rootId: 'root-a', rootDir: root.path);
      port.tidyRenamedImpl = (_) => const [
        SyncRenamedEntry(old: 'Before', new_: 'After'),
      ];
      final controller = SyncController(port: port);
      addTearDown(controller.dispose);

      await tester.pumpWidget(
        MaterialApp(
          home: PickerScreen(
            root: root.path,
            dir: root.path,
            supportDir: support,
            syncController: controller,
            isPairedSubtree: true,
          ),
        ),
      );
      await settlePicker(tester);

      await controller.cycle();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('sync-notice')), findsOneWidget);

      final navigator = tester.state<NavigatorState>(find.byType(Navigator));
      navigator.push(
        MaterialPageRoute<void>(
          builder: (_) => const Scaffold(body: Text('a card')),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('sync-notice')), findsNothing);

      navigator.pop();
      await tester.pumpAndSettle();

      expect(
        find.byKey(const Key('sync-notice')),
        findsNothing,
        reason:
            'the documented list notice goes when a learner opens a deck; '
            'returning before its original timeout must not resurrect it',
      );
    },
  );

  testWidgets('opening and closing the workspace sheet keeps the sync notice', (
    tester,
  ) async {
    final support = tempDir('alix-b1dfa660-sheet-support-');
    final root = tempDir('alix-b1dfa660-sheet-root-');
    final port = FakeSyncPort(rootId: 'root-a', rootDir: root.path);
    port.tidyRenamedImpl = (_) => const [
      SyncRenamedEntry(old: 'Before', new_: 'After'),
    ];
    final controller = SyncController(port: port);
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        home: PickerScreen(
          root: root.path,
          dir: root.path,
          supportDir: support,
          syncController: controller,
          isPairedSubtree: true,
          hasWorkspaceSheet: true,
        ),
      ),
    );
    await settlePicker(tester);

    await controller.cycle();
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('sync-notice')), findsOneWidget);

    await tester.tap(find.byKey(const Key('bar-workspace')));
    await tester.pumpAndSettle();
    expect(find.byType(BottomSheet), findsOneWidget);

    tester.state<NavigatorState>(find.byType(Navigator)).pop();
    await tester.pumpAndSettle();

    expect(
      find.byKey(const Key('sync-notice')),
      findsOneWidget,
      reason:
          'the workspace sheet overlays the list without opening study '
          'content or navigating away, so it must not consume the only '
          'successful-sync notice',
    );
  });

  testWidgets(
    'two quick sync results leave no notice over the screen that then '
    'covers the list',
    (tester) async {
      final support = tempDir('alix-548758d5-queued-support-');
      final root = tempDir('alix-548758d5-queued-root-');
      final port = FakeSyncPort(rootId: 'root-a', rootDir: root.path);
      port.tidyRenamedImpl = (_) => const [
        SyncRenamedEntry(old: 'Before', new_: 'After'),
      ];
      final controller = SyncController(port: port);
      addTearDown(controller.dispose);

      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(
                    builder: (_) => PickerScreen(
                      root: root.path,
                      dir: root.path,
                      title: 'Nested',
                      supportDir: support,
                      syncController: controller,
                      isPairedSubtree: true,
                      isPushedRoute: true,
                    ),
                  ),
                ),
                child: const Text('Open nested picker'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open nested picker'));
      await settlePicker(tester);

      await controller.cycle();
      await tester.pump();
      await controller.cycle();
      await tester.pump();
      expect(find.byKey(const Key('sync-notice')), findsOneWidget);

      tester
          .state<NavigatorState>(find.byType(Navigator))
          .push(
            MaterialPageRoute<void>(
              builder: (_) => const Scaffold(body: Text('a card')),
            ),
          );
      await tester.pumpAndSettle();

      expect(find.text('a card'), findsOneWidget);
      expect(tester.takeException(), isNull);
      expect(find.byKey(const Key('sync-notice')), findsNothing);
    },
  );

  testWidgets(
    'a newer sync result does not clear an unrelated picker message',
    (tester) async {
      final support = tempDir('alix-2e61fad5-message-support-');
      final root = tempDir('alix-2e61fad5-message-root-');
      final port = FakeSyncPort(rootId: 'root-a', rootDir: root.path);
      port.tidyRenamedImpl = (_) => const [
        SyncRenamedEntry(old: 'Before', new_: 'After'),
      ];
      final controller = SyncController(port: port);
      addTearDown(controller.dispose);
      final messengerKey = GlobalKey<ScaffoldMessengerState>();

      await tester.pumpWidget(
        MaterialApp(
          scaffoldMessengerKey: messengerKey,
          home: PickerScreen(
            root: root.path,
            dir: root.path,
            supportDir: support,
            syncController: controller,
            isPairedSubtree: true,
          ),
        ),
      );
      await settlePicker(tester);

      messengerKey.currentState!.showSnackBar(
        const SnackBar(
          key: Key('unrelated-notice'),
          content: Text('Paired with desk'),
        ),
      );
      await tester.pump();
      await controller.cycle();
      await tester.pump();
      await controller.cycle();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));

      expect(
        find.byKey(const Key('unrelated-notice')),
        findsOneWidget,
        reason:
            'replacing this picker\'s queued sync result must not remove a '
            'pairing, review, or save message owned by another producer',
      );
    },
  );
}
