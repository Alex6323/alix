// Tier-1 mobile tests: the Dart-visible bridge API and the screens, driven
// against the REAL embedded core (frb's default loader picks up the host
// dylib from rust/target/release/; `make mobile-test` builds it first).
// Time is injected through the bridge's nowMs, so nothing here sleeps.
import 'dart:io';

import 'package:flutter/material.dart' hide Badge;
import 'package:flutter_svg/flutter_svg.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/bridge/review_bridge.dart';
import 'package:alix_mobile/main.dart';
import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/platform_access.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/src/rust/api/listing.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/api/simple.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';

import 'support/deck_fixture.dart';
import 'support/picker_listing.dart';

/// The platform seam's test double: no channels exist under `flutter test`.
class FakeAccess implements PlatformAccess {
  @override
  Future<String?> appVersion() async => '9.9.9+9';
}

/// Introduced at T0, quizzed once the cooldown has elapsed. 301000 = the
/// core's DEFAULT_INTRODUCTION_COOLDOWN_MS (5 min, src/scheduler.rs) + 1s; keep
/// them in step.
final t0 = BigInt.from(1000000);
final later = BigInt.from(1000000 + 301000);

/// A decks root with one loose deck and one workspace member deck. Cards
/// carry explicit ids: `listRoot`/`listMembers` are read-only and never
/// stamp, so an unstamped card would never count as due.
Directory makeRoot() {
  final root = Directory.systemTemp.createTempSync('alix-decks-');
  writeTestDeck(
    '${root.path}/loose.md',
    '---\ntitle: Loose\n---\n## capital of france?\nParis\n<!-- id: card-capital -->\n',
  );
  Directory('${root.path}/ws/decks').createSync(recursive: true);
  File('${root.path}/ws/alix.toml').writeAsStringSync('title = "Ws"\n');
  writeTestDeck(
    '${root.path}/ws/decks/m.md',
    '## q1\na1\n<!-- id: card-q1 -->\n\n'
        '## q2\na2\n<!-- id: card-q2 -->\n\n'
        '## q3\na3\n<!-- id: card-q3 -->\n\n'
        '## q4\na4\n<!-- id: card-q4 -->\n',
  );
  return root;
}

/// Introduces every card of a deck at T0 through the real bridge, so a session
/// opened at `later` serves the first quiz. The store lands wherever the
/// core routes it.
void introduceAll(String deck, String root) {
  final s = ReviewSession.open(deckPath: deck, rootDir: root, nowMs: t0);
  var state = s.state();
  while (state.introducing) {
    state = s.introduce(nowMs: t0);
  }
}

String onlyProgressDocument(String stateRoot) {
  final files = Directory(
    '$stateRoot/.alix/progress',
  ).listSync().whereType<File>().toList();
  expect(files, hasLength(1));
  return files.single.readAsStringSync();
}

InlineRun expectMathRun(
  List<InlineRun> runs,
  String source, {
  bool display = false,
}) {
  final run = runs.firstWhere(
    (candidate) => candidate.math != null && candidate.text == source,
  );
  expect(run.text, source);
  expect(run.math!.display, display);
  expect(run.math!.error, isNull);
  expect(run.math!.svg, startsWith('<svg'));
  expect(run.math!.svg, contains('<path'));
  expect(run.math!.svg, isNot(contains('<text')));
  return run;
}

void main() {
  setUp(answerPathProvider);
  setUpAll(() async => RustLib.init());

  test('listing sees the workspace and the loose deck', () async {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    final rows = (await listRoot(
      root: root.path,
      nowMs: t0,
      profile: false,
    )).entries;
    expect(rows.map((r) => (r.title, r.isWorkspace, r.due)).toList(), [
      ('Ws', true, true),
      ('Loose', false, true),
    ], reason: 'the workspace comes before the loose deck');
    final members = (await listMembers(
      root: root.path,
      dir: '${root.path}/ws',
      nowMs: t0,
      profile: false,
    )).entries;
    expect(members.single.title, 'm');
  });

  test('review bridge carries a cloze card\'s filled question steps', () {
    final root = Directory.systemTemp.createTempSync('alix-front-steps-');
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = '${root.path}/group.md';
    writeTestDeck(
      deck,
      '## carpals\n'
      'The scaphoid and the lunate.\n'
      '<!-- blank: span [w] hidden="scaphoid" b:a1b2c3 -->\n'
      '<!-- blank: span [w] hidden="lunate" b:d4e5f6 -->\n'
      '<!-- id: card-group -->\n',
    );
    final card = const ReviewBridgeFactory()
        .open(deckPath: deck, rootDir: root.path)
        .state
        .card!;

    String answers(List<InlineRunModel> runs) => [
      for (final run in runs)
        if (run.answer) run.text,
    ].join('|');
    final masked = [card.front, for (final run in card.frontRuns) run.text];
    expect(
      masked.join(),
      allOf(isNot(contains('scaphoid')), isNot(contains('lunate'))),
      reason: 'masked question: $masked',
    );
    expect(card.frontSteps.length, 2, reason: 'one step per own blank');
    expect(
      answers(card.frontSteps[0].frontRuns),
      'scaphoid',
      reason: 'step 1 fills the first blank only',
    );
    expect(
      card.frontSteps[0].frontRuns.map((run) => run.text).join(),
      contains('⍰'),
      reason: 'step 1 still asks the second blank',
    );
    expect(
      answers(card.frontSteps[1].frontRuns),
      'scaphoid|lunate',
      reason: 'step 2 fills both',
    );
  });

  test('review bridge carries shared math runs across every card surface', () {
    final root = Directory.systemTemp.createTempSync('alix-math-bridge-');
    addTearDown(() => root.deleteSync(recursive: true));

    final choiceDeck = '${root.path}/choice.md';
    writeTestDeck(
      choiceDeck,
      '## What does \$E = mc^2\$ describe?\n'
      '- [x] **\$E = mc^2\$**\n'
      '- [ ] \$F = ma\$\n'
      '<!-- choices: single -->\n'
      '> [!NOTE]\n'
      '> Energy and mass use \$E = mc^2\$.\n'
      '> - [x] Includes \$c^2\$\n'
      '<!-- id: card-choice -->\n',
    );
    final choice = ReviewSession.open(
      deckPath: choiceDeck,
      rootDir: root.path,
      nowMs: t0,
    ).state();
    final choiceCard = choice.card!;
    expect(choiceCard.note.single.badge, Badge.note);
    final mappedChoice = const ReviewBridgeFactory()
        .open(deckPath: choiceDeck, rootDir: root.path)
        .state
        .card!;
    expect(mappedChoice.note.single.badge, ReviewBadge.note);
    expectMathRun(choiceCard.frontRuns, 'E = mc^2');
    expectMathRun(
      choice.choiceRuns!.expand((runs) => runs).toList(),
      'E = mc^2',
    );
    final noteRuns = <InlineRun>[];
    for (final unit in choiceCard.note.expand((note) => note.units)) {
      switch (unit) {
        case ContentUnit_Sentence(:final runs):
          noteRuns.addAll(runs);
        case ContentUnit_Checklist(:final items):
          noteRuns.addAll(items.expand((item) => item.runs));
        case ContentUnit_Code():
        case ContentUnit_Diagram():
        case ContentUnit_Table():
        case ContentUnit_Quote():
          break;
      }
    }
    expectMathRun(noteRuns, 'E = mc^2');
    expectMathRun(noteRuns, 'c^2');

    final displayDeck = '${root.path}/display.md';
    writeTestDeck(
      displayDeck,
      '## Evaluate\n'
      '\$\$\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}\$\$\n'
      '<!-- id: card-display -->\n',
    );
    final display = ReviewSession.open(
      deckPath: displayDeck,
      rootDir: root.path,
      nowMs: t0,
    ).state().card!;
    expectMathRun(
      display.backRuns.single,
      r'\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}',
      display: true,
    );

    final clozeDeck = '${root.path}/cloze.md';
    writeTestDeck(
      clozeDeck,
      '## Complete\n'
      '\$x = alpha + beta\$\n'
      '<!-- blank: span hidden="alpha" b:a1b2c3 -->\n'
      '<!-- blank: span hidden="beta" b:d4e5f6 -->\n'
      '<!-- id: card-cloze -->\n',
    );
    final cloze = ReviewSession.open(
      deckPath: clozeDeck,
      rootDir: root.path,
      nowMs: t0,
    ).state().card!;
    final clozeRun = cloze.frontRuns.firstWhere((run) => run.math != null);
    expect(clozeRun.text, contains('⍰'));
    expect(clozeRun.text, contains('⬚'));
    expect(clozeRun.text, isNot(contains('alpha')));
    expect(clozeRun.text, isNot(contains('beta')));
    expect(clozeRun.math!.svg, contains('<path'));
    expect(clozeRun.math!.svg, isNot(contains('<text')));
    expect(clozeRun.math!.error, isNull);

    final explainDeck = '${root.path}/explain.md';
    writeTestDeck(
      explainDeck,
      '## Explain\n'
      'The roots use \$x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\$.\n'
      'The discriminant is \$b^2 - 4ac\$.\n'
      '<!-- id: card-explain -->\n',
    );
    final introduction = ReviewSession.open(
      deckPath: explainDeck,
      rootDir: root.path,
      depth: Depth.reconstruct,
      nowMs: t0,
    );
    introduction.introduce(nowMs: t0);
    final explain = ReviewSession.open(
      deckPath: explainDeck,
      rootDir: root.path,
      depth: Depth.reconstruct,
      nowMs: later,
    ).state();
    expect(explain.mode, Mode.explain);
    expectMathRun(
      explain.keypointRuns!.expand((runs) => runs).toList(),
      r'x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}',
    );
  });

  test('review bridge carries a bare pipe table as an aligned table unit', () {
    final root = Directory.systemTemp.createTempSync('alix-table-bridge-');
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = '${root.path}/table.md';
    writeTestDeck(
      deck,
      '## Name the columns\n'
      '| h1 | h2 |\n'
      '|:---|---:|\n'
      '| **a** | b |\n'
      '| c |\n'
      '<!-- id: card-table -->\n',
    );
    final card = ReviewSession.open(
      deckPath: deck,
      rootDir: root.path,
      nowMs: t0,
    ).state().card!;
    final table = card.backUnits.whereType<ContentUnit_Table>().single;
    expect(table.aligns, [CellAlign.left, CellAlign.right]);
    expect(
      table.header.map((cell) => cell.map((run) => run.text).join()).toList(),
      ['h1', 'h2'],
    );
    expect(table.rows, hasLength(2));
    expect(table.rows[0][0].single.bold, isTrue, reason: 'cell styling holds');
    expect(table.rows[1], hasLength(2), reason: 'a short row pads');
    expect(table.rows[1][1], isEmpty, reason: 'the padded cell is empty');
  });

  test('review bridge serves a select-all card and grades the exact set', () {
    final root = Directory.systemTemp.createTempSync('alix-multi-bridge-');
    addTearDown(() => root.deleteSync(recursive: true));

    final deck = '${root.path}/multi.md';
    writeTestDeck(
      deck,
      '## Which are even?\n'
      '- [x] two\n'
      '- [ ] three\n'
      '- [x] four\n'
      '<!-- choices: multiple -->\n'
      '<!-- id: card-multi -->\n',
    );
    final session = ReviewSession.open(
      deckPath: deck,
      rootDir: root.path,
      nowMs: t0,
    );
    final state = session.state();
    expect(state.choicesMultiple, isTrue, reason: 'the wire flags select-all');
    expect(state.choices!.toSet(), {
      'two',
      'three',
      'four',
    }, reason: 'every authored option is served');

    final correct = <int>[
      state.choices!.indexOf('two'),
      state.choices!.indexOf('four'),
    ];
    final wrong = session.chooseMulti(
      chosen: [state.choices!.indexOf('three')],
    );
    expect(wrong!.passed, isFalse, reason: 'a wrong set fails');
    expect(
      wrong.correct.toSet(),
      correct.map(BigInt.from).toSet(),
      reason: 'the feedback surfaces the full correct set',
    );

    final right = session.chooseMulti(chosen: correct);
    expect(
      right!.passed,
      isTrue,
      reason: 'exact set equality passes regardless of pick order',
    );

    final singleDeck = '${root.path}/single.md';
    writeTestDeck(
      singleDeck,
      '## Pick one\n'
      '- [x] yes\n'
      '- [ ] no\n'
      '<!-- choices: single -->\n'
      '<!-- id: card-single -->\n',
    );
    final single = ReviewSession.open(
      deckPath: singleDeck,
      rootDir: root.path,
      nowMs: t0,
    );
    expect(
      single.chooseMulti(chosen: const [0]),
      isNull,
      reason: 'a cross-shape submission is refused, not graded',
    );

    final portDeck = '${root.path}/multi-port.md';
    writeTestDeck(
      portDeck,
      '## Which are odd?\n'
      '- [ ] two\n'
      '- [x] three\n'
      '- [x] five\n'
      '<!-- choices: multiple -->\n'
      '<!-- id: card-multiport -->\n',
    );
    final port = const ReviewBridgeFactory().open(
      deckPath: portDeck,
      rootDir: root.path,
    );
    final portState = port.state;
    expect(
      portState.choicesMultiple,
      isTrue,
      reason: 'the port model carries the select-all flag',
    );
    final mapped = port.chooseMulti([
      portState.choices!.indexOf('three'),
      portState.choices!.indexOf('five'),
    ]);
    expect(mapped!.passed, isTrue, reason: 'the port grades the exact set');
    expect(
      mapped.chosen,
      {portState.choices!.indexOf('three'), portState.choices!.indexOf('five')},
      reason: 'the port model returns int index sets, chosen as submitted',
    );
    expect(
      mapped.correct,
      mapped.chosen,
      reason: 'a passing submission equals the correct set',
    );
    final missed = port.chooseMulti([portState.choices!.indexOf('two')]);
    expect(missed!.chosen, {
      portState.choices!.indexOf('two'),
    }, reason: 'the port keeps the submitted picks as chosen');
    expect(
      missed.correct,
      {portState.choices!.indexOf('three'), portState.choices!.indexOf('five')},
      reason: 'the port keeps the authored answers as correct, not the picks',
    );
    expect(missed.passed, isFalse);
  });

  test('a grade persists into the workspace store, on injected time', () {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = '${root.path}/ws/decks/m.md';
    introduceAll(deck, root.path);

    final s = ReviewSession.open(
      deckPath: deck,
      rootDir: root.path,
      nowMs: later,
    );
    expect(s.state().introducing, isFalse);
    expect(s.state().mode, Mode.flip);
    s.grade(grade: Grade.pass, nowMs: later);
    final store = onlyProgressDocument('${root.path}/ws');
    expect(store, contains('"stability"'));
    final rootProgress = Directory('${root.path}/.alix/progress');
    expect(
      !rootProgress.existsSync() ||
          rootProgress.listSync().whereType<File>().every(
            (file) => !file.readAsStringSync().contains('"stability"'),
          ),
      isTrue,
      reason: 'the loose-deck root store stays untouched (or was never made)',
    );
  });

  test('openTutorial opens the shipped tutorial as a tutorial walk', () {
    final base = Directory.systemTemp.createTempSync('alix-tutorial-');
    addTearDown(() => base.deleteSync(recursive: true));

    final walk = WalkSession.openTutorial(baseDir: base.path, nowMs: t0);
    expect(
      walk.isTutorial(),
      isTrue,
      reason: 'the tutorial walk carries its flag',
    );
    expect(walk.state().total, 9, reason: 'the tutorial serves nine cards');
    expect(File('${base.path}/tutorial.md').existsSync(), isTrue);
  });

  test('choice options and feedback stay in lockstep', () {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = '${root.path}/ws/decks/m.md';
    introduceAll(deck, root.path);
    // Recognize is pick-only: arm the deck's cached distractors so it renders a
    // real pick (on a phone these arrive by syncing the desktop's augmentation).
    seedChoiceDistractors(deckPath: deck, rootDir: root.path);

    final s = ReviewSession.open(
      deckPath: deck,
      rootDir: root.path,
      depth: Depth.recognize,
      nowMs: later,
    );
    final options = s.state().choices;
    expect(options, isNotNull);
    expect(options!.length, 4);
    final correct = s.choose(chosen: 0)!.correct;
    expect(s.choose(chosen: correct.toInt())!.passed, isTrue);
    expect(s.state().choices, options, reason: 'options hold still');
  });

  testWidgets('the picker lists and drills into the workspace', (tester) async {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    await tester.pumpWidget(MaterialApp(home: PickerScreen(root: root.path)));
    await settlePicker(tester);
    expect(find.text('Loose'), findsOneWidget);
    await tester.tap(find.text('Ws'));
    await settlePicker(tester);
    expect(find.text('m'), findsOneWidget);
  });

  group('workspace deadlines ({#deadlines} on the phone)', () {
    String ymd(DateTime d) =>
        '${d.year.toString().padLeft(4, '0')}'
        '-${d.month.toString().padLeft(2, '0')}'
        '-${d.day.toString().padLeft(2, '0')}';

    testWidgets('a set deadline shows as the row chip and the drill-in lede', (
      tester,
    ) async {
      final root = makeRoot();
      addTearDown(() => root.deleteSync(recursive: true));
      // The picker lists at wall-clock time, so the fixture's date is
      // wall-clock relative too; assertions avoid the exact day count.
      final date = ymd(DateTime.now().add(const Duration(days: 5)));
      File(
        '${root.path}/ws/alix.local.toml',
      ).writeAsStringSync('[review]\ndeadline = "$date"\n');

      await tester.pumpWidget(
        MaterialApp(
          theme: alixDark(),
          home: PickerScreen(root: root.path),
        ),
      );
      await settlePicker(tester);
      expect(
        find.textContaining('🎯 $date'),
        findsOneWidget,
        reason: 'the workspace row carries the quiet chip',
      );

      await tester.tap(find.text('Ws'));
      await settlePicker(tester);
      expect(
        find.textContaining('mastered'),
        findsOneWidget,
        reason: 'the drill-in lede shows the fuller readout',
      );
    });

    testWidgets('the workspace sheet sets a deadline and Clear removes it', (
      tester,
    ) async {
      final root = makeRoot();
      addTearDown(() => root.deleteSync(recursive: true));
      final manifest = File('${root.path}/ws/alix.local.toml');

      await tester.pumpWidget(
        MaterialApp(
          theme: alixDark(),
          home: PickerScreen(root: root.path),
        ),
      );
      await settlePicker(tester);
      expect(find.textContaining('🎯'), findsNothing);

      Future<void> openSheet() async {
        await tester.tap(find.text('Ws'));
        await settlePicker(
          tester,
          until: () =>
              find.byKey(const Key('bar-workspace')).evaluate().isNotEmpty,
        );
        await tester.tap(find.byKey(const Key('bar-workspace')));
        await tester.pumpAndSettle();
      }

      Future<void> backToRoot({required bool chip}) async {
        await tester.tap(find.byType(BackButton));
        await settlePicker(
          tester,
          until: () =>
              find.byKey(const Key('bar-workspace')).evaluate().isEmpty &&
              find.textContaining('🎯').evaluate().isNotEmpty == chip,
        );
      }

      // Set: open the workspace, its sheet, "Ready by…", accept the date
      // picker's default (today, inside the allowed range).
      await openSheet();
      await tester.tap(find.text('Ready by…'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('OK'));
      await settlePicker(
        tester,
        until: () => find.textContaining('🎯').evaluate().isNotEmpty,
      );
      final today = ymd(DateTime.now());
      expect(manifest.readAsStringSync(), contains('deadline = "$today"'));
      expect(
        find.textContaining('🎯'),
        findsOneWidget,
        reason: 'set: the opened workspace shows its deadline at once',
      );
      await backToRoot(chip: true);
      expect(
        find.textContaining('🎯'),
        findsOneWidget,
        reason: 'set: the row in the list shows the chip after going back',
      );

      // Clear: the sheet now offers it; the file and the chip both drop it.
      await openSheet();
      expect(find.textContaining('currently $today'), findsOneWidget);
      await tester.tap(find.text('Clear deadline'));
      await settlePicker(
        tester,
        until: () => find.textContaining('🎯').evaluate().isEmpty,
      );
      expect(manifest.readAsStringSync(), isNot(contains('deadline')));
      await backToRoot(chip: false);
      expect(
        find.textContaining('🎯'),
        findsNothing,
        reason: 'clear: the row in the list drops the chip',
      );
    });
  });

  testWidgets('About shows the app and the embedded core versions', (
    tester,
  ) async {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    await tester.pumpWidget(
      AlixApp(
        prepared: Prepared(root: root.path, device: 'phone-test'),
        access: FakeAccess(),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('picker-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('About'));
    await tester.pumpAndSettle();
    expect(find.text('mobile 9.9.9+9 / core ${coreVersion()}'), findsOneWidget);
  });

  testWidgets(
    'the one quiet Support line lives behind the main list menu, not on a study surface',
    (tester) async {
      final root = makeRoot();
      addTearDown(() => root.deleteSync(recursive: true));
      await tester.pumpWidget(
        AlixApp(
          prepared: Prepared(root: root.path, device: 'phone-test'),
          access: FakeAccess(),
        ),
      );
      await tester.pumpAndSettle();

      // Not on the picker (a study surface).
      expect(find.textContaining('sponsors/Alex6323'), findsNothing);

      await tester.tap(find.byKey(const Key('picker-menu')));
      await tester.pumpAndSettle();

      // Opening the menu shows only the item's label, not the ask copy/link.
      expect(find.text('Support Alix'), findsOneWidget);
      expect(find.textContaining('sponsors/Alex6323'), findsNothing);

      await tester.tap(find.text('Support Alix'));
      await tester.pumpAndSettle();

      expect(
        find.textContaining('Telling someone who studies is the best support'),
        findsOneWidget,
      );
      expect(find.text('https://github.com/sponsors/Alex6323'), findsOneWidget);
    },
  );

  group('theme picker (T6.2)', () {
    testWidgets('startup resolves the saved theme via themeById', (
      tester,
    ) async {
      final root = makeRoot();
      addTearDown(() => root.deleteSync(recursive: true));
      await tester.pumpWidget(
        AlixApp(
          prepared: Prepared(
            root: root.path,
            device: 'phone-test',
            themeId: 'dracula',
          ),
        ),
      );
      await tester.pumpAndSettle();

      final theme = Theme.of(tester.element(find.byType(PickerScreen)));
      expect(
        theme.colorScheme.surface,
        themeById('dracula').colorScheme.surface,
      );
    });

    testWidgets('no saved theme resolves to the dark default', (tester) async {
      final root = makeRoot();
      addTearDown(() => root.deleteSync(recursive: true));
      await tester.pumpWidget(
        AlixApp(
          prepared: Prepared(root: root.path, device: 'phone-test'),
        ),
      );
      await tester.pumpAndSettle();

      final theme = Theme.of(tester.element(find.byType(PickerScreen)));
      expect(theme.colorScheme.surface, alixDark().colorScheme.surface);
    });

    testWidgets('an unknown saved theme id falls back to dark, no crash', (
      tester,
    ) async {
      final root = makeRoot();
      addTearDown(() => root.deleteSync(recursive: true));
      await tester.pumpWidget(
        AlixApp(
          prepared: Prepared(
            root: root.path,
            device: 'phone-test',
            themeId: 'not-a-real-theme',
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(tester.takeException(), isNull);
      final theme = Theme.of(tester.element(find.byType(PickerScreen)));
      expect(theme.colorScheme.surface, alixDark().colorScheme.surface);
    });

    testWidgets(
      'the theme sheet lists themes grouped Dark/Light with the current '
      'one marked, and tapping a theme re-themes the app live and persists',
      (tester) async {
        final support = Directory.systemTemp.createTempSync('alix-support-');
        addTearDown(() => support.deleteSync(recursive: true));
        final root = makeRoot();
        addTearDown(() => root.deleteSync(recursive: true));

        await tester.pumpWidget(
          AlixApp(
            prepared: Prepared(root: root.path, device: 'phone-test'),
            persistTheme: (id) => setTheme(id, support: support),
          ),
        );
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('picker-menu')));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Theme'));
        await tester.pumpAndSettle();

        // Grouped under the two mode headers.
        expect(find.text('DARK'), findsOneWidget);
        final scrollable = find.descendant(
          of: find.byKey(const ValueKey('theme-sheet-list')),
          matching: find.byType(Scrollable),
        );
        await tester.scrollUntilVisible(
          find.text('LIGHT'),
          300,
          scrollable: scrollable,
        );
        expect(find.text('LIGHT'), findsOneWidget);

        // No saved theme yet: the dark default carries the one current-marker.
        await tester.scrollUntilVisible(
          find.byKey(const ValueKey('theme-tile-dark')),
          -300,
          scrollable: scrollable,
        );
        expect(
          find.descendant(
            of: find.byKey(const ValueKey('theme-tile-dark')),
            matching: find.byIcon(Icons.check),
          ),
          findsOneWidget,
        );
        expect(
          find.descendant(
            of: find.byKey(const ValueKey('theme-tile-dracula')),
            matching: find.byIcon(Icons.check),
          ),
          findsNothing,
        );

        await tester.tap(find.byKey(const ValueKey('theme-tile-dracula')));
        await tester.pumpAndSettle();

        // The sheet closed; the whole app re-themed live, with no restart.
        // (The picker is offstage under the Settings page now that Theme dwells
        // there, but it re-themes all the same.)
        expect(find.byKey(const ValueKey('theme-sheet-list')), findsNothing);
        final theme = Theme.of(
          tester.element(find.byType(PickerScreen, skipOffstage: false)),
        );
        expect(
          theme.colorScheme.surface,
          themeById('dracula').colorScheme.surface,
        );

        // Persisted via the injected seam.
        expect(readTheme(support), 'dracula');
      },
    );
  });

  test('keypointGrade maps the tally like core', () {
    expect(keypointGrade(covered: 0, total: 3), Grade.fail);
    expect(keypointGrade(covered: 2, total: 3), Grade.partial);
    expect(keypointGrade(covered: 3, total: 3), Grade.pass);
    expect(
      keypointGrade(covered: 0, total: 0),
      Grade.pass,
      reason: 'no rubric, nothing to miss',
    );
  });

  testWidgets('the explain checklist derives the grade from the ticks', (
    tester,
  ) async {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    // A seen multi-line flip card at Reconstruct renders as Explain; with no
    // cached keypoints the rubric falls back to the authored back lines.
    final deck = '${root.path}/why.md';
    writeTestDeck(
      deck,
      '## why does spacing work?\n'
      'recall strengthens the memory\n'
      'stronger memories fade more slowly\n'
      '<!-- id: card-why -->\n',
    );
    final backdated = BigInt.from(
      DateTime.now().millisecondsSinceEpoch - 600000,
    );
    final s = ReviewSession.open(
      deckPath: deck,
      rootDir: root.path,
      nowMs: backdated,
    );
    s.introduce(nowMs: backdated);

    await tester.pumpWidget(
      MaterialApp(
        home: ReviewScreen(
          deckPath: deck,
          rootDir: root.path,
          depth: ReviewDepth.reconstruct,
        ),
      ),
    );
    expect(find.text('why does spacing work?'), findsOneWidget);
    await tester.tap(find.text('Reveal'));
    await tester.pump();

    // The rubric renders as tickable keypoint rows; the verdict chip mirrors
    // the tally. Nothing ticked reads as a fail.
    expect(find.byKey(const ValueKey('kp-0')), findsOneWidget);
    expect(find.byKey(const ValueKey('kp-1')), findsOneWidget);
    expect(find.text('Failed'), findsOneWidget);

    // Tick both keypoints: the verdict chip flips to pass.
    await tester.tap(find.byKey(const ValueKey('kp-0')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('kp-1')));
    await tester.pump();
    expect(find.text('Passed'), findsOneWidget);

    // The verdict chip commits the tick-derived grade. The store's review
    // history records the grade itself, so a full tally MUST land as a Pass;
    // the done screen alone can't tell (a Fail also floors the card).
    await tester.tap(find.text('Passed'));
    await tester.pump();
    expect(find.text('SESSION COMPLETE'), findsOneWidget);
    final store = onlyProgressDocument(root.path);
    expect(store, contains('"reconstruct"'));
    expect(
      store,
      contains('"Pass"'),
      reason: 'all keypoints ticked grades as a Pass, not a Fail',
    );
  });

  testWidgets('review screen renders shared math on every review surface', (
    tester,
  ) async {
    final root = Directory.systemTemp.createTempSync('alix-math-screen-');
    addTearDown(() => root.deleteSync(recursive: true));

    final choiceDeck = '${root.path}/choice.md';
    writeTestDeck(
      choiceDeck,
      '## What does \$E = mc^2\$ describe?\n'
      '- [x] **\$E = mc^2\$**\n'
      '- [ ] \$F = ma\$\n'
      '<!-- choices: single -->\n'
      '> [!NOTE]\n'
      '> Energy and mass use \$E = mc^2\$.\n'
      '> - [x] Includes \$c^2\$\n'
      '<!-- id: card-choice -->\n',
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: ReviewScreen(
          key: UniqueKey(),
          deckPath: choiceDeck,
          rootDir: root.path,
          depth: ReviewDepth.recall,
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byType(SvgPicture), findsAtLeast(3));
    final beforeNote = find.byType(SvgPicture).evaluate().length;
    await tester.tap(find.byKey(const ValueKey('option-0')));
    await tester.pump();
    await tester.tap(find.text('Check'));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('bar-notes')));
    await tester.pumpAndSettle();
    expect(find.byType(SvgPicture), findsAtLeast(beforeNote + 2));
    await tester.tap(find.byKey(const ValueKey('notes-sheet-close')));
    await tester.pumpAndSettle();

    final displayDeck = '${root.path}/display.md';
    writeTestDeck(
      displayDeck,
      '## Evaluate\n'
      '\$\$\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}\$\$\n'
      '<!-- id: card-display -->\n',
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: alixLight(),
        home: ReviewScreen(
          key: UniqueKey(),
          deckPath: displayDeck,
          rootDir: root.path,
          depth: ReviewDepth.recall,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Reveal'));
    await tester.pumpAndSettle();
    expect(find.byType(SvgPicture), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const ValueKey('answer-region')),
        matching: find.byWidgetPredicate(
          (widget) => widget is FittedBox && widget.fit == BoxFit.scaleDown,
        ),
      ),
      findsOneWidget,
    );
    expect(tester.takeException(), isNull);

    final clozeDeck = '${root.path}/cloze.md';
    writeTestDeck(
      clozeDeck,
      '## Complete\n'
      '\$x = alpha + beta\$\n'
      '<!-- blank: span hidden="alpha" b:a1b2c3 -->\n'
      '<!-- blank: span hidden="beta" b:d4e5f6 -->\n'
      '<!-- id: card-cloze -->\n',
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: ReviewScreen(
          key: UniqueKey(),
          deckPath: clozeDeck,
          rootDir: root.path,
          depth: ReviewDepth.recall,
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byType(SvgPicture), findsOneWidget);
    expect(find.textContaining('alpha', findRichText: true), findsNothing);
    expect(find.textContaining('beta', findRichText: true), findsNothing);

    final explainDeck = '${root.path}/explain.md';
    writeTestDeck(
      explainDeck,
      '## Explain\n'
      'The roots use \$x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\$.\n'
      'The discriminant is \$b^2 - 4ac\$.\n'
      '<!-- id: card-explain -->\n',
    );
    final backdated = BigInt.from(
      DateTime.now().millisecondsSinceEpoch - 600000,
    );
    ReviewSession.open(
      deckPath: explainDeck,
      rootDir: root.path,
      depth: Depth.reconstruct,
      nowMs: backdated,
    ).introduce(nowMs: backdated);
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: ReviewScreen(
          key: UniqueKey(),
          deckPath: explainDeck,
          rootDir: root.path,
          depth: ReviewDepth.reconstruct,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Reveal'));
    await tester.pump();
    expect(find.byKey(const ValueKey('kp-0')), findsOneWidget);
    expect(find.byType(SvgPicture), findsAtLeast(4));

    final malformedDeck = '${root.path}/malformed.md';
    writeTestDeck(
      malformedDeck,
      '## Broken \$\\frac{1\$\n'
      'still reviewable\n'
      '<!-- id: card-malformed -->\n',
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: alixLight(),
        home: ReviewScreen(
          key: UniqueKey(),
          deckPath: malformedDeck,
          rootDir: root.path,
          depth: ReviewDepth.recall,
        ),
      ),
    );
    await tester.pump();
    expect(
      find.textContaining('math could not render', findRichText: true),
      findsOneWidget,
    );
  });

  // TypeLine against the real core: one field at a time, the checked prefix
  // retained, and the open field emptied only after the server accepted it.
  // Codex proved mobile opened every field at once; this walks the whole
  // sequence rather than one render.
  testWidgets('typeline reconstructs one step at a time on a phone', (
    tester,
  ) async {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = '${root.path}/ordered.md';
    final backdated = BigInt.from(
      DateTime.now().millisecondsSinceEpoch - 600000,
    );
    writeTestDeck(
      deck,
      '---\ntitle: Ordered\n---\n## the two steps?\n'
      'first step\nsecond step\n'
      '<!-- reveal: line -->\n<!-- id: card-ordered -->\n',
    );
    final session = ReviewSession.open(
      deckPath: deck,
      rootDir: root.path,
      nowMs: backdated,
    );
    session.introduce(nowMs: backdated);

    await tester.pumpWidget(
      MaterialApp(
        home: ReviewScreen(
          deckPath: deck,
          rootDir: root.path,
          depth: ReviewDepth.reconstruct,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(
      find.byType(TextField),
      findsOneWidget,
      reason: 'the first step is asked alone',
    );
    await tester.enterText(find.byType(TextField), 'first step');
    await tester.tap(find.text('Check'));
    await tester.pumpAndSettle();

    expect(
      find.byType(TextField),
      findsOneWidget,
      reason: 'the second step is asked alone too',
    );
    expect(
      tester.widget<TextField>(find.byType(TextField)).controller?.text,
      '',
      reason: 'an accepted step empties the field it was typed into',
    );
    await tester.enterText(find.byType(TextField), 'second step');
    await tester.tap(find.text('Check'));
    await tester.pumpAndSettle();

    expect(
      find.byType(TextField),
      findsNothing,
      reason: 'the final step closes the card',
    );
    expect(find.text('Got it'), findsOneWidget);
  });

  testWidgets('cloze fields submit directive order through the real core', (
    tester,
  ) async {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = '${root.path}/phone-cloze.md';
    final backdated = BigInt.from(
      DateTime.now().millisecondsSinceEpoch - 600000,
    );
    writeTestDeck(
      deck,
      '## fill the pair\n'
      'alpha then beta\n'
      '<!-- blank: span [g] hidden="beta" b:a1b2c3 -->\n'
      '<!-- blank: span [g] hidden="alpha" b:d4e5f6 -->\n'
      '<!-- id: card-11111111111111111111111111 -->\n',
    );
    final session = ReviewSession.open(
      deckPath: deck,
      rootDir: root.path,
      nowMs: backdated,
    );
    session.introduce(nowMs: backdated);

    await tester.pumpWidget(
      MaterialApp(
        home: ReviewScreen(
          deckPath: deck,
          rootDir: root.path,
          depth: ReviewDepth.reconstruct,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey('cloze-field-0')), findsOneWidget);
    expect(find.byKey(const ValueKey('cloze-field-1')), findsOneWidget);
    await tester.enterText(
      find.byKey(const ValueKey('cloze-field-0')),
      'alpha',
    );
    await tester.enterText(find.byKey(const ValueKey('cloze-field-1')), 'beta');
    await tester.tap(find.text('Submit'));
    await tester.pumpAndSettle();

    expect(find.byType(TextField), findsNothing);
    expect(find.text('Got it'), findsOneWidget);
    final question = tester
        .widgetList<RichText>(
          find.descendant(
            of: find.byKey(const ValueKey('question-region')),
            matching: find.byType(RichText),
          ),
        )
        .map((rich) => rich.text.toPlainText())
        .join(' ');
    expect(question, contains('alpha'));
    expect(question, contains('beta'));
  });

  testWidgets('review flows from reveal to grade on a due card', (
    tester,
  ) async {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = '${root.path}/loose.md';
    // Backdate the introduction far enough that the real clock is past the
    // cooldown (5 min default): the UI (which always uses the wall clock)
    // then serves the first quiz immediately.
    final backdated = BigInt.from(
      DateTime.now().millisecondsSinceEpoch - 600000,
    );
    final s = ReviewSession.open(
      deckPath: deck,
      rootDir: root.path,
      nowMs: backdated,
    );
    s.introduce(nowMs: backdated);

    await tester.pumpWidget(
      MaterialApp(
        home: ReviewScreen(
          deckPath: deck,
          rootDir: root.path,
          depth: ReviewDepth.recall,
        ),
      ),
    );
    expect(find.text('capital of france?'), findsOneWidget);
    await tester.tap(find.text('Reveal'));
    await tester.pump();
    expect(find.text('Paris'), findsOneWidget);

    // The grade trio carries the web's labels, each tinted from the tokens.
    final tokens = Theme.of(tester.element(find.text('Got it'))).alix;
    Color? chipColor(String label) =>
        tester.widget<Text>(find.text(label)).style?.color;
    expect(chipColor('Missed it'), tokens.again);
    expect(chipColor('Partly'), tokens.warn);
    expect(chipColor('Got it'), tokens.good);

    await tester.tap(find.text('Got it'));
    await tester.pump();
    await tester.tap(find.text('Next'));
    await tester.pump();
    expect(find.text('SESSION COMPLETE'), findsOneWidget);
    expect(onlyProgressDocument(root.path), contains('"stability"'));
  });

  testWidgets(
    'an un-augmented deck at Recognize opens an empty pick-only session',
    (tester) async {
      // Recognize is pick-only: a one-card un-augmented deck can build no pick, so
      // the session schedules nothing (the picker greys Recognize out for such a
      // deck). Opened directly, the screen shows the done state, never a card —
      // no plain-flip fallback, and no dead-end.
      final root = makeRoot();
      addTearDown(() => root.deleteSync(recursive: true));
      final deck = '${root.path}/loose.md';

      await tester.pumpWidget(
        MaterialApp(
          theme: alixDark(),
          home: ReviewScreen(
            deckPath: deck,
            rootDir: root.path,
            depth: ReviewDepth.recognize,
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        find.text('SESSION COMPLETE'),
        findsOneWidget,
        reason:
            'a pick-only Recognize session over an un-augmented deck is empty',
      );
      expect(find.text('capital of france?'), findsNothing);
    },
  );

  testWidgets('a choice pick washes the correct option green', (tester) async {
    final root = makeRoot();
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = '${root.path}/ws/decks/m.md';
    introduceAll(deck, root.path);
    // Recognize is pick-only: arm the deck's cached distractors so it renders a
    // real pick (on a phone these arrive by syncing the desktop's augmentation).
    seedChoiceDistractors(deckPath: deck, rootDir: root.path);

    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: ReviewScreen(
          deckPath: deck,
          rootDir: root.path,
          depth: ReviewDepth.recognize,
        ),
      ),
    );
    await tester.pumpAndSettle();
    final tokens = Theme.of(tester.element(find.byType(ReviewScreen))).alix;
    // Options render as bordered rows keyed by index; pick the first.
    expect(find.byKey(const ValueKey('option-0')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('option-0')));
    await tester.pump();
    await tester.tap(find.text('Check'));
    await tester.pump();

    // After a pick the correct option tints green (its number and text),
    // and the pick locks (the row is no longer a tappable Material/InkWell).
    final greens = tester
        .widgetList<Text>(find.byType(Text))
        .where((t) => t.style?.color == tokens.good)
        .length;
    expect(
      greens,
      greaterThanOrEqualTo(1),
      reason: 'the correct option washes green',
    );
    expect(
      find.descendant(
        of: find.byKey(const ValueKey('option-0')),
        matching: find.byType(InkWell),
      ),
      findsNothing,
      reason: 'the options lock after a pick',
    );
  });
}
