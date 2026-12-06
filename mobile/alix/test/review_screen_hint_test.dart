import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart' show ReviewChip;
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';

import 'support/deck_fixture.dart';

void main() {
  setUpAll(() async => RustLib.init());

  Directory deckRoot(String name, String contents) {
    final root = Directory.systemTemp.createTempSync('alix-hints-$name-');
    writeTestDeck('${root.path}/facts.md', contents);
    addTearDown(() {
      if (root.existsSync()) root.deleteSync(recursive: true);
    });
    return root;
  }

  Directory support() {
    final dir = Directory.systemTemp.createTempSync('alix-hints-support-');
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  void makeDue(Directory root) {
    final then = BigInt.from(
      DateTime.now().millisecondsSinceEpoch -
          const Duration(minutes: 10).inMilliseconds,
    );
    final session = ReviewSession.open(
      deckPath: '${root.path}/facts.md',
      rootDir: root.path,
      nowMs: then,
    );
    while (session.state(nowMs: then).introducing) {
      session.introduce(nowMs: then);
    }
  }

  Future<void> pumpReview(
    WidgetTester tester,
    Directory root, {
    ReviewDepth depth = ReviewDepth.recall,
    bool skipIntroduction = false,
  }) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: ReviewScreen(
          key: ValueKey(root.path),
          deckPath: '${root.path}/facts.md',
          rootDir: root.path,
          depth: depth,
          skipIntroduction: skipIntroduction,
          supportDir: support(),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  /// A chip or bar glyph that can be tapped; a dimmed one does not count.
  Finder chip(String label) => find.ancestor(
    of: find.text(label),
    matching: find.byWidgetPredicate(
      (widget) => widget is InkWell && widget.onTap != null,
    ),
  );

  Future<void> tapChip(WidgetTester tester, String label) async {
    final target = chip(label);
    expect(target, findsOneWidget, reason: 'the $label chip is offered');
    await tester.ensureVisible(target);
    await tester.tap(target);
    await tester.pumpAndSettle();
  }

  Future<void> closeHelp(WidgetTester tester) async {
    await tester.tap(find.byKey(const ValueKey('topic-sheet-close')));
    await tester.pumpAndSettle();
  }

  const twoHints =
      '## q?\n'
      '> [!TIP]\n'
      '> first clue\n\n'
      '> [!TIP]\n'
      '> second clue\n\n'
      '---\n'
      'answer\n';

  testWidgets('hints open on demand and stack oldest first', (
    tester,
  ) async {
    final root = deckRoot('stack', twoHints);
    makeDue(root);
    await pumpReview(tester, root);

    expect(chip('Hint'), findsOneWidget);
    expect(find.text('first clue'), findsNothing);
    await tapChip(tester, 'Hint');

    expect(find.byKey(const ValueKey('hint-sheet-title')), findsOneWidget);
    expect(find.text('first clue'), findsOneWidget);
    expect(find.text('second clue'), findsNothing);
    expect(find.byKey(const ValueKey('next-hint')), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('next-hint')));
    await tester.pumpAndSettle();
    expect(find.text('second clue'), findsOneWidget);
    expect(
      tester.getTopLeft(find.text('first clue')).dy,
      lessThan(tester.getTopLeft(find.text('second clue')).dy),
      reason: 'authored order is retained in the stack',
    );
    expect(find.byKey(const ValueKey('next-hint')), findsNothing);

    await closeHelp(tester);
    await tapChip(tester, 'Hint');
    expect(find.text('first clue'), findsOneWidget);
    expect(find.text('second clue'), findsOneWidget);
    final reveal = tester.widget<ReviewChip>(
      find.widgetWithText(ReviewChip, 'Reveal'),
    );
    reveal.onTap!();
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('hint-sheet-title')), findsNothing);
    expect(chip('Hint'), findsNothing, reason: 'the answer ended the offer');
  });

  testWidgets('the bar runs Context, Hint, Skip under the primary', (
    tester,
  ) async {
    final root = deckRoot(
      'order',
      '# Capitals\nUse the river and country together.\n\n$twoHints',
    );
    makeDue(root);
    await pumpReview(tester, root);

    final context = tester.getCenter(chip('Context'));
    final hint = tester.getCenter(chip('Hint'));
    final skip = tester.getCenter(chip('Skip'));
    final reveal = tester.getRect(chip('Reveal'));
    expect(
      context.dx < hint.dx && hint.dx < skip.dx,
      isTrue,
      reason: 'Context $context, Hint $hint, Skip $skip',
    );
    expect(reveal.bottom, lessThan(context.dy), reason: 'Reveal sits above the bar');
  });

  testWidgets('Skip in the bar serves the next card, and there is no menu', (
    tester,
  ) async {
    final root = deckRoot('skip', '## One?\nA.\n\n## Two?\nB.\n');
    makeDue(root);
    await pumpReview(tester, root);
    final first = find.text('One?').evaluate().isNotEmpty ? 'One?' : 'Two?';
    final second = first == 'One?' ? 'Two?' : 'One?';
    expect(find.byKey(const ValueKey('review-menu')), findsNothing);

    await tapChip(tester, 'Skip');
    expect(find.text(second), findsOneWidget, reason: 'skip served the other card');
    expect(find.text(first), findsNothing);

    await tapChip(tester, 'Reveal');
    expect(
      find.byKey(const ValueKey('bar-skip')),
      findsNothing,
      reason: 'an answered card offers no skip',
    );
  });

  testWidgets('after the answer the context sheet offers no hints, and one sheet is up at a time', (
    tester,
  ) async {
    final root = deckRoot(
      'answered',
      '# Capitals\nUse the river and country together.\n\n$twoHints',
    );
    makeDue(root);
    await pumpReview(tester, root);
    await tapChip(tester, 'Reveal');
    await tapChip(tester, 'Partly');
    final context = tester.widget<InkWell>(chip('Context'));
    context.onTap!();
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey('topic-sheet-title')), findsOneWidget);
    expect(
      find.text('first clue'),
      findsNothing,
      reason: 'a hint opened now would lower the grade',
    );
    expect(find.byKey(const ValueKey('next-hint')), findsNothing);
    final hide = tester.widget<InkWell>(chip('Hide'));
    hide.onTap!();
    await tester.pumpAndSettle();
    expect(
      find.byKey(const ValueKey('hide-sheet')),
      findsNothing,
      reason: 'a second sheet does not open over the first',
    );
  });

  testWidgets('context and hints each open their own sheet', (
    tester,
  ) async {
    final root = deckRoot(
      'own-sheets',
      '# Capitals\nUse the river and country together.\n\n$twoHints',
    );
    makeDue(root);
    await pumpReview(tester, root);
    final inSheet = find.byType(BottomSheet);
    Finder sheetChip(String label) => find.descendant(
      of: inSheet,
      matching: find.widgetWithText(ReviewChip, label),
    );

    await tapChip(tester, 'Context');
    expect(find.byKey(const ValueKey('topic-sheet-title')), findsOneWidget);
    expect(find.text('Use the river and country together.'), findsOneWidget);
    expect(sheetChip('Hint'), findsNothing, reason: 'context sheet: no Hint chip');
    expect(find.text('first clue'), findsNothing, reason: 'context sheet: no hint text');
    expect(find.byKey(const ValueKey('next-hint')), findsNothing);

    await closeHelp(tester);
    await tapChip(tester, 'Hint');
    expect(find.byKey(const ValueKey('hint-sheet-title')), findsOneWidget);
    expect(find.text('first clue'), findsOneWidget);
    expect(sheetChip('Context'), findsNothing, reason: 'hint sheet: no Context chip');
    expect(
      find.text('Use the river and country together.'),
      findsNothing,
      reason: 'hint sheet: none of the topic prose',
    );
    await tester.tap(find.byKey(const ValueKey('next-hint')));
    await tester.pumpAndSettle();
    expect(find.text('second clue'), findsOneWidget);

    await closeHelp(tester);
    await tapChip(tester, 'Context');
    expect(find.text('Use the river and country together.'), findsOneWidget);
    expect(find.text('first clue'), findsNothing, reason: 'context again: no hint text');

    await closeHelp(tester);
    await tapChip(tester, 'Hint');
    expect(find.text('first clue'), findsOneWidget, reason: 'reopened: first hint kept');
    expect(find.text('second clue'), findsOneWidget, reason: 'reopened: second hint kept');
  });

  testWidgets('the Hint chip follows every answer-production boundary', (
    tester,
  ) async {
    final hintless = deckRoot('hintless', '## q?\nanswer\n');
    makeDue(hintless);
    await pumpReview(tester, hintless);
    expect(
      chip('Hint'),
      findsNothing,
      reason: 'a card without hints offers none',
    );

    final introduction = deckRoot('introduction', twoHints);
    await pumpReview(tester, introduction);
    expect(
      chip('Hint'),
      findsNothing,
      reason: 'introduction shows no hint offer',
    );

    final choice = deckRoot(
      'choice',
      '## capital?\n'
      '> [!TIP]\n'
      '> it is in France\n\n'
      '---\n'
      '- [x] Paris\n'
      '- [ ] Rome\n'
      '<!-- choices: single -->\n',
    );
    makeDue(choice);
    await pumpReview(tester, choice, depth: ReviewDepth.recognize);
    expect(chip('Hint'), findsOneWidget, reason: 'choice is unanswered');
    await tester.tap(find.text('Paris'));
    await tester.pumpAndSettle();
    expect(chip('Hint'), findsOneWidget, reason: 'a pick is not an answer');
    await tester.tap(chip('Check'));
    await tester.pumpAndSettle();
    expect(
      chip('Hint'),
      findsNothing,
      reason: 'a checked choice answers the card',
    );

    final typing = deckRoot('typing', twoHints);
    makeDue(typing);
    await pumpReview(tester, typing, depth: ReviewDepth.reconstruct);
    expect(chip('Hint'), findsOneWidget, reason: 'typing is unchecked');
    await tester.enterText(find.byType(TextField), 'answer');
    await tapChip(tester, 'Submit');
    expect(
      chip('Hint'),
      findsNothing,
      reason: 'a typed check answers the card',
    );

    final lines = deckRoot(
      'lines',
      '## ordered?\n'
      '> [!TIP]\n'
      '> start at the beginning\n\n'
      '---\n'
      'first\n'
      'second\n'
      '<!-- reveal: line -->\n',
    );
    makeDue(lines);
    await pumpReview(tester, lines);
    expect(chip('Hint'), findsOneWidget, reason: 'no line is revealed');
    await tapChip(tester, 'Reveal');
    expect(chip('Hint'), findsOneWidget, reason: 'more answer lines remain');
    await tapChip(tester, 'Reveal next');
    expect(
      chip('Hint'),
      findsNothing,
      reason: 'the last line ends the offer',
    );
  });

  testWidgets('a both-direction card offers hints only on its forward half', (
    tester,
  ) async {
    final root = deckRoot(
      'both',
      '$twoHints<!-- direction: both -->\n',
    );
    makeDue(root);
    await pumpReview(tester, root);

    expect(
      chip('Hint'),
      findsOneWidget,
      reason: 'forward carries the authored hints',
    );
    await tapChip(tester, 'Reveal');
    await tapChip(tester, 'Got it');
    expect(
      chip('Hint'),
      findsNothing,
      reason: 'the generated reverse has no hints',
    );
  });
}
