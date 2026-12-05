import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/walk_screen.dart';

import 'support/app_fonts.dart';
import 'support/deck_fixture.dart';

const _question =
    '## What does the borrow checker say about this function?\n'
    '```rust\n'
    'fn longest<\'a>(left: &\'a str, right: &\'a str) -> &\'a str {\n'
    '    let mut best = left;\n'
    '    for candidate in [left, right] {\n'
    '        if candidate.len() > best.len() {\n'
    '            best = candidate;\n'
    '        }\n'
    '    }\n'
    '    let owned = String::from(best);\n'
    '    let view = owned.as_str();\n'
    '    println!("{view}");\n'
    '    let lengths = [left.len(), right.len()];\n'
    '    for length in lengths {\n'
    '        println!("{length}");\n'
    '    }\n'
    '    let total: usize = lengths.iter().sum();\n'
    '    println!("{total}");\n'
    '    assert!(total >= best.len());\n'
    '    best\n'
    '}\n'
    '```\n\n'
    '---\n';

String _option(int number) =>
    'Option $number ties the returned reference to the shorter of the two '
    'input lifetimes, whatever the loop picked';

String _deck(String choices, List<bool> right) =>
    '$_question${_options(choices, right)}';

String _options(String choices, List<bool> right) =>
    '${[for (var i = 0; i < right.length; i++) '- [${right[i] ? 'x' : ' '}] ${_option(i + 1)}\n'].join()}'
    '<!-- choices: $choices -->\n';

enum _Surface { review, walk }

void main() {
  setUpAll(() async {
    await RustLib.init();
    await loadAppFonts();
  });

  Directory temp(String name) {
    final dir = Directory.systemTemp.createTempSync('alix-choice-scroll-$name-');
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

  Future<void> pumpSurface(
    WidgetTester tester,
    _Surface surface,
    String deck,
  ) async {
    final root = temp(surface.name);
    writeTestDeck('${root.path}/facts.md', deck);
    if (surface == _Surface.review) makeDue(root);
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: switch (surface) {
          _Surface.review => ReviewScreen(
            key: ValueKey(root.path),
            deckPath: '${root.path}/facts.md',
            rootDir: root.path,
            depth: ReviewDepth.recognize,
            supportDir: temp('support'),
          ),
          _Surface.walk => WalkScreen(
            key: ValueKey(root.path),
            deckPath: '${root.path}/facts.md',
            rootDir: root.path,
            supportDir: temp('support'),
          ),
        },
      ),
    );
    await tester.pumpAndSettle();
  }

  final region = find.byKey(const ValueKey('answer-region'));
  final questionRegion = find.byKey(const ValueKey('question-region'));

  ScrollPosition scrollOf(WidgetTester tester, Finder region) => tester
      .state<ScrollableState>(
        find.descendant(of: region, matching: find.byType(Scrollable)),
      )
      .position;

  ScrollPosition answerScroll(WidgetTester tester) => scrollOf(tester, region);

  Future<double> scrollDown(WidgetTester tester, Finder region) async {
    await tester.drag(region, const Offset(0, -120));
    await tester.pumpAndSettle();
    return scrollOf(tester, region).pixels;
  }

  Offset visibleOptionPoint(WidgetTester tester) {
    final view = tester.getRect(region).deflate(24);
    for (var index = 0; index < 4; index++) {
      final seen = tester
          .getRect(find.byKey(ValueKey('option-$index')))
          .intersect(view);
      if (seen.height > 40) return seen.center;
    }
    fail('no option shows 40 px inside the answer region $view');
  }

  const rows = [
    (_Surface.review, 'single', [false, false, true, false], 'Check'),
    (_Surface.review, 'multiple', [true, false, true, false], 'Submit'),
    (_Surface.walk, 'single', [false, false, true, false], 'Check'),
    (_Surface.walk, 'multiple', [true, false, true, false], 'Submit'),
  ];

  for (final (surface, choices, right, submit) in rows) {
    final row = '${surface.name}, $choices';
    testWidgets('answering a scrolled choice card keeps the options where '
        'they were read ($row)', (tester) async {
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);

      await pumpSurface(tester, surface, _deck(choices, right));
      expect(
        answerScroll(tester).maxScrollExtent,
        greaterThan(100),
        reason: '$row, shown: the options must overflow their region',
      );

      final questionScrolled = await scrollDown(tester, questionRegion);
      final scrolled = await scrollDown(tester, region);
      expect(
        math.min(questionScrolled, scrolled),
        greaterThan(60),
        reason:
            '$row, dragged: the question scrolled to $questionScrolled, '
            'the answer to $scrolled',
      );

      await tester.tapAt(visibleOptionPoint(tester));
      await tester.pumpAndSettle();
      expect(
        answerScroll(tester).pixels,
        scrolled,
        reason:
            '$row, picked: offset ${answerScroll(tester).pixels}, '
            'was $scrolled before the tap',
      );
      await tester.tap(find.text(submit));
      await tester.pumpAndSettle();

      expect(
        find.text('Hide'),
        findsOneWidget,
        reason: '$row, answered: the bar of an answered card offers Hide',
      );
      for (final (name, finder, before) in [
        ('question', questionRegion, questionScrolled),
        ('answer', region, scrolled),
      ]) {
        final after = scrollOf(tester, finder);
        final kept = before.clamp(0.0, after.maxScrollExtent);
        expect(
          after.pixels,
          kept,
          reason:
              '$row, answered: the $name offset is ${after.pixels}, was '
              '$before before the pick, and the answered region scrolls to '
              '${after.maxScrollExtent}',
        );
        expect(
          kept,
          greaterThan(0),
          reason: '$row, answered: the $name can still hold a scrolled offset',
        );
      }
    });
  }

  for (final surface in _Surface.values) {
    testWidgets('the next card starts at the top of both regions '
        '(${surface.name})', (tester) async {
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);

      final card = _deck('single', [false, false, true, false]);
      await pumpSurface(tester, surface, '$card\n$card');
      final questionScrolled = await scrollDown(tester, questionRegion);
      final scrolled = await scrollDown(tester, region);
      expect(
        math.min(questionScrolled, scrolled),
        greaterThan(60),
        reason:
            '${surface.name}, dragged: the question scrolled to '
            '$questionScrolled, the answer to $scrolled',
      );

      await tester.tapAt(visibleOptionPoint(tester));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Check'));
      await tester.pumpAndSettle();
      final onward = find.ancestor(
        of: find.textContaining(RegExp(r'^(Next|Continue)$')),
        matching: find.byWidgetPredicate(
          (widget) => widget is InkWell && widget.onTap != null,
        ),
      );
      expect(
        onward,
        findsOneWidget,
        reason: '${surface.name}, answered: one way on to the next card',
      );
      await tester.tap(onward);
      await tester.pumpAndSettle();

      expect(
        find.text('Hide'),
        findsNothing,
        reason: '${surface.name}, next card: it is not answered yet',
      );
      expect(
        (
          scrollOf(tester, questionRegion).pixels,
          scrollOf(tester, region).pixels,
        ),
        (0.0, 0.0),
        reason: '${surface.name}, next card: question and answer offsets',
      );
    });
  }
}
