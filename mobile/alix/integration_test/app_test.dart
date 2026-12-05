// Tier-2 mobile e2e: the full app widget tree on a REAL device target (the
// Linux desktop window in CI, an emulator for the on-Android tier), driving
// picker -> review -> grade against the real core and asserting the store
// file. A tap opens straight at the deck's remembered depth (T5.1a, item
// 10): no depth sheet on this path. The introduction is backdated through the
// bridge so the wall-clock UI serves a quiz immediately; nothing sleeps.
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/main.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';

import '../test/support/deck_fixture.dart';

String onlyProgressDocument(String stateRoot) {
  final files = Directory('$stateRoot/.alix/progress')
      .listSync()
      .whereType<File>()
      .toList();
  expect(files, hasLength(1));
  return files.single.readAsStringSync();
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  testWidgets('pick a deck, review a due card, the grade lands in the store',
      (tester) async {
    final root = Directory.systemTemp.createTempSync('alix-e2e-');
    addTearDown(() => root.deleteSync(recursive: true));
    writeTestDeck(
      '${root.path}/greek.md',
      '---\ntitle: Greek\n---\n## capital of greece?\nAthens\n',
    );
    // Introduced ten minutes "ago" (past the 5-min default introduction cooldown):
    // the app, on the wall clock, serves the quiz.
    final backdated =
        BigInt.from(DateTime.now().millisecondsSinceEpoch - 600000);
    ReviewSession.open(
      deckPath: '${root.path}/greek.md',
      rootDir: root.path,
      nowMs: backdated,
    ).introduce(nowMs: backdated);

    await tester.pumpWidget(AlixApp(
      prepared: Prepared(root: root.path, device: 'e2e-test'),
    ));
    await tester.pumpAndSettle();
    expect(find.text('Greek'), findsWidgets);

    await tester.tap(find.text('Greek').first);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Recall'));
    await tester.pumpAndSettle();

    expect(find.text('capital of greece?'), findsOneWidget);
    await tester.tap(find.text('Reveal'));
    await tester.pumpAndSettle();
    expect(find.text('Athens'), findsOneWidget);
    await tester.tap(find.text('Got it'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Next'));
    await tester.pumpAndSettle();
    expect(find.text('SESSION COMPLETE'), findsOneWidget);

    final store = onlyProgressDocument(root.path);
    expect(store, contains('"stability"'));
    expect(store, contains('"history"'));
  });

  testWidgets('walk a deck, miss one card, and the next walk serves it first',
      (tester) async {
    final root = Directory.systemTemp.createTempSync('alix-e2e-walk-');
    addTearDown(() => root.deleteSync(recursive: true));
    writeTestDeck(
      '${root.path}/capitals.md',
      '---\ntitle: Capitals\n---\n## capital of italy?\nRome\n\n'
          '## capital of spain?\nMadrid\n',
    );

    await tester.pumpWidget(AlixApp(
      prepared: Prepared(root: root.path, device: 'e2e-test'),
    ));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Capitals').first);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Walk'));
    await tester.pumpAndSettle();

    expect(find.text('capital of italy?'), findsOneWidget);
    await tester.tap(find.text('Reveal'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Missed it'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Next'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Reveal'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Got it'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Next'));
    await tester.pumpAndSettle();
    expect(find.text('WALK COMPLETE'), findsOneWidget);

    final store = onlyProgressDocument(root.path);
    expect(store, contains(RegExp(r'"walk_grade":\s*"Fail"')));
    expect(store, contains(RegExp(r'"walk_grade":\s*"Pass"')));
    expect(store, isNot(contains('"history"')));

    await tester.tap(find.text('Next walk'));
    await tester.pumpAndSettle();
    expect(find.text('capital of italy?'), findsOneWidget);
    expect(find.text('1 left'), findsOneWidget);
  });
}
