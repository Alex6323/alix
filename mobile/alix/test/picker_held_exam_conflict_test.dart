import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/exam_screen.dart';
import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/src/rust/api/exam.dart' as exam_bridge;
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/sync/sync_controller.dart';
import 'package:alix_mobile/sync/sync_models.dart';
import 'package:alix_mobile/sync/sync_sheet.dart';
import 'package:alix_mobile/sync_client.dart';

import 'support/deck_fixture.dart';
import 'support/picker_listing.dart';

void main() {
  setUpAll(() async => RustLib.init());

  testWidgets(
    'Continue rechecks a conflict published before the held exam route opens',
    (tester) async {
      final root = Directory.systemTemp.createTempSync(
        'alix-held-conflict-root-',
      );
      final support = Directory.systemTemp.createTempSync(
        'alix-held-conflict-support-',
      );
      addTearDown(() {
        if (root.existsSync()) root.deleteSync(recursive: true);
        if (support.existsSync()) support.deleteSync(recursive: true);
      });
      final workspace = Directory('${root.path}/ws');
      Directory('${workspace.path}/decks').createSync(recursive: true);
      File('${workspace.path}/alix.toml').writeAsStringSync('title = "Ws"\n');
      final deck = File('${workspace.path}/decks/deck.md');
      writeTestDeck(deck.path, '---\ntitle: Deck\n---\n## q\na\n');

      final start = exam_bridge.examSittingStart(
        deckPath: deck.path,
        rootDir: root.path,
        needsWorkOnly: false,
        nowMs: BigInt.from(1000),
      );
      exam_bridge.heldExamReceive(
        rootDir: root.path,
        carriedJson: File(
          '../../tests/contracts/CarriedReplyDto.json',
        ).readAsStringSync(),
        start: start,
      );

      final pages = _PageRouteCounter();
      final syncController = _YieldingHeldConflictController(
        deckId: start.deckId,
      );
      syncController.onPublish = () => pages.pushed;
      addTearDown(syncController.dispose);
      await tester.pumpWidget(
        MaterialApp(
          navigatorObservers: [pages],
          home: PickerScreen(
            root: root.path,
            dir: workspace.path,
            title: 'Ws',
            supportDir: support,
            syncController: syncController,
            isPairedSubtree: true,
            isPushedRoute: true,
          ),
        ),
      );
      await settlePicker(tester);

      final continueItem = find.byKey(const Key('bar-continue'));
      expect(find.textContaining('exam in progress ('), findsOneWidget);
      expect(tester.widget<InkWell>(continueItem).onTap, isNotNull);
      final pagesBefore = pages.pushed;

      syncController.arm();
      tester.widget<InkWell>(continueItem).onTap!();
      await tester.pumpAndSettle();

      expect(syncController.conflicted, isTrue);
      expect(
        syncController.pagesPushedAtPublish,
        pagesBefore,
        reason: 'the conflict became visible before the exam route was pushed',
      );
      expect(
        find.byType(ExamScreen),
        findsNothing,
        reason: 'a conflict visible before navigation must gate the held exam',
      );
      expect(find.byType(SyncReportSheet), findsOneWidget);
    },
  );
}

class _YieldingHeldConflictController extends ChangeNotifier
    implements SyncController {
  _YieldingHeldConflictController({required this.deckId});

  final String deckId;
  bool _armed = false;
  bool _published = false;
  bool conflicted = false;
  int Function()? onPublish;
  int? pagesPushedAtPublish;

  void arm() => _armed = true;

  @override
  bool get running => false;

  @override
  SyncReport? get lastReport => null;

  @override
  bool get reportUnread => false;

  @override
  String? get statusLine => null;

  @override
  String? takeNotice() => null;

  @override
  List<SyncEntryState> get pairedEntries => [
    SyncEntryState(
      entry: 'ws',
      kind: 'workspace',
      fingerprint: '0000000000001',
      decks: [
        SyncDeckState(
          deckId: deckId,
          path: 'decks/deck.md',
          unpushed: false,
        ),
      ],
    ),
  ];

  @override
  List<SyncPendingConflict> get pendingConflicts {
    if (_armed && !_published) {
      _published = true;
      scheduleMicrotask(() {
        pagesPushedAtPublish = onPublish?.call();
        conflicted = true;
        notifyListeners();
      });
    }
    return conflicted
        ? [
            SyncPendingConflict(
              deckId: deckId,
              label: 'Ws/deck.md',
              conflict: const PairedConflictPush(desktopRevision: 2),
            ),
          ]
        : const [];
  }

  @override
  Set<String> get unpushedEntries => const {};

  @override
  List<SyncEntry> get availableEntries => const [];

  @override
  void markReportRead() {}

  @override
  Future<void> cycle({String? entry, bool everyListed = false}) async {}

  @override
  Future<void> pushOne(String deckId) async {}

  @override
  Future<void> resolve(String deckId, {required bool keepPhone}) async {
    conflicted = false;
    notifyListeners();
  }

  @override
  Future<void> removeOrphan(String entry) async {}
}

class _PageRouteCounter extends NavigatorObserver {
  int pushed = 0;

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) {
    pushed++;
    super.didPush(route, previousRoute);
  }
}
