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

  Rect optionRect(WidgetTester tester, int index) =>
      tester.getRect(find.byKey(ValueKey('option-$index')));

  bool whollyShown(WidgetTester tester, int index) {
    final view = tester.getRect(region);
    final option = optionRect(tester, index);
    return option.top >= view.top - 0.5 && option.bottom <= view.bottom + 0.5;
  }

  List<int> shownAt(WidgetTester tester, List<bool> right) => [
    for (var shown = 0; shown < right.length; shown++)
      for (var authored = 0; authored < right.length; authored++)
        if (right[authored] &&
            find
                .descendant(
                  of: find.byKey(ValueKey('option-$shown')),
                  matching: find.textContaining(
                    'Option ${authored + 1} ',
                    findRichText: true,
                  ),
                )
                .evaluate()
                .isNotEmpty)
          shown,
  ];

  // The core shuffles the options of every sitting, so a law about where the
  // correct option lies opens sittings until one puts it there.
  Future<List<int>> pumpUntil(
    WidgetTester tester,
    _Surface surface,
    String deck,
    List<bool> right,
    String row,
    Future<bool> Function(List<int> correct) suits,
  ) async {
    for (var sitting = 0; sitting < 400; sitting++) {
      await pumpSurface(tester, surface, deck);
      final correct = shownAt(tester, right);
      if (await suits(correct)) return correct;
    }
    fail('$row: 400 sittings never shuffled the correct options into place');
  }

  // The edge of a region that hides content fades over this much of it.
  const fade = 36.0;

  Future<double> scrollOptionToTop(WidgetTester tester, int index) async {
    final position = scrollOf(tester, region);
    position.jumpTo(
      (position.pixels +
              optionRect(tester, index).top -
              tester.getRect(region).top -
              fade -
              4)
          .clamp(0.0, position.maxScrollExtent),
    );
    await tester.pumpAndSettle();
    return position.pixels;
  }

  const rows = [
    (_Surface.review, 'single', [false, true, false, false], null),
    (_Surface.review, 'multiple', [false, true, false, false], 'Submit'),
    (_Surface.walk, 'single', [false, true, false, false], null),
    (_Surface.walk, 'multiple', [false, true, false, false], 'Submit'),
  ];

  for (final (surface, choices, right, submit) in rows) {
    final row = '${surface.name}, $choices';
    testWidgets('answering a scrolled choice card keeps the options where '
        'they were read ($row)', (tester) async {
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);

      final correct = (await pumpUntil(
        tester,
        surface,
        _deck(choices, right),
        right,
        row,
        (correct) async => correct.single == 1,
      )).single;
      expect(
        answerScroll(tester).maxScrollExtent,
        greaterThan(100),
        reason: '$row, shown: the options must overflow their region',
      );

      final questionScrolled = await scrollDown(tester, questionRegion);
      final scrolled = await scrollOptionToTop(tester, correct);
      expect(
        math.min(questionScrolled, scrolled),
        greaterThan(60),
        reason:
            '$row, dragged: the question scrolled to $questionScrolled, '
            'the answer to $scrolled',
      );

      await tester.tapAt(visibleOptionPoint(tester));
      await tester.pumpAndSettle();
      if (submit != null) {
        expect(
          answerScroll(tester).pixels,
          scrolled,
          reason:
              '$row, toggled: offset ${answerScroll(tester).pixels}, '
              'was $scrolled before the tap',
        );
        await tester.tap(find.text(submit));
        await tester.pumpAndSettle();
      }

      expect(
        find.text('Hide'),
        findsOneWidget,
        reason: '$row, answered: the bar of an answered card offers Hide',
      );
      expect(
        whollyShown(tester, correct),
        isTrue,
        reason:
            '$row, answered: this law is about a correct option in view, and '
            'option $correct at ${optionRect(tester, correct)} is not whole '
            'inside ${tester.getRect(region)}',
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

  const shortQuestion = '## Which lifetime does the result carry?\n';
  const one = [false, true, false, false, false, false];
  const two = [false, true, false, false, true, false];

  bool below(WidgetTester tester, int index) =>
      optionRect(tester, index).top >= tester.getRect(region).bottom;
  bool above(WidgetTester tester, int index) =>
      optionRect(tester, index).bottom <= tester.getRect(region).top;
  // Whole in view with room to spare: the answered card's region is shorter
  // by the row of grades.
  bool wellInView(WidgetTester tester, int index) =>
      optionRect(tester, index).top >= tester.getRect(region).top &&
      optionRect(tester, index).bottom <= tester.getRect(region).bottom - 160;

  final revealRows =
      <
        (
          String,
          String,
          List<bool>,
          bool,
          bool Function(WidgetTester, List<int>),
          int? Function(List<int>),
        )
      >[
        (
          'below',
          'single',
          one,
          false,
          (tester, correct) => below(tester, correct.single),
          (correct) => correct.single,
        ),
        (
          'above',
          'single',
          one,
          true,
          (tester, correct) => above(tester, correct.single),
          (correct) => correct.single,
        ),
        (
          'in view',
          'single',
          one,
          false,
          (tester, correct) => wellInView(tester, correct.single),
          (correct) => null,
        ),
        (
          'one in view, one below',
          'multiple',
          two,
          false,
          (tester, correct) =>
              wellInView(tester, correct.first) && below(tester, correct.last),
          (correct) => correct.last,
        ),
        (
          'both below',
          'multiple',
          two,
          false,
          (tester, correct) => correct.every((index) => below(tester, index)),
          (correct) => correct.first,
        ),
        (
          'both in view',
          'multiple',
          two,
          false,
          (tester, correct) =>
              correct.every((index) => wellInView(tester, index)),
          (correct) => null,
        ),
      ];

  for (final surface in _Surface.values) {
    for (final (name, choices, right, fromEnd, placed, expected)
        in revealRows) {
      final row = '${surface.name}, $choices, correct $name';
      testWidgets('a wrong answer brings the first correct option that is '
          'out of view into view, and moves nothing otherwise ($row)', (
        tester,
      ) async {
        tester.view.physicalSize = const Size(1080, 2280);
        tester.view.devicePixelRatio = 3;
        addTearDown(tester.view.reset);

        final correct = await pumpUntil(
          tester,
          surface,
          '$shortQuestion${_options(choices, right)}',
          right,
          row,
          (correct) async {
            if (fromEnd) {
              answerScroll(tester).jumpTo(answerScroll(tester).maxScrollExtent);
              await tester.pumpAndSettle();
            }
            return placed(tester, correct);
          },
        );
        final brought = expected(correct);
        final before = answerScroll(tester).pixels;
        final tapped = [
          for (var index = 0; index < right.length; index++)
            if (!correct.contains(index) && whollyShown(tester, index)) index,
        ].first;

        await tester.tap(find.byKey(ValueKey('option-$tapped')));
        await tester.pumpAndSettle();
        if (choices == 'multiple') {
          await tester.tap(find.text('Submit'));
          await tester.pumpAndSettle();
        }
        expect(
          find.text('Hide'),
          findsOneWidget,
          reason: '$row, answered: the bar of an answered card offers Hide',
        );

        final view = tester.getRect(region);
        final after = answerScroll(tester).pixels;
        if (brought == null) {
          expect(
            (after, correct.every((index) => whollyShown(tester, index))),
            (before, true),
            reason:
                '$row, answered: correct options $correct were in view, the '
                'offset went from $before to $after in $view',
          );
          return;
        }
        final option = optionRect(tester, brought);
        expect(
          whollyShown(tester, brought),
          isTrue,
          reason:
              '$row, answered: correct option $brought of $correct at '
              '$option is not whole inside the options region $view (offset '
              '$before to $after)',
        );
        final edge = fromEnd
            ? option.top - view.top
            : view.bottom - option.bottom;
        final atEnd =
            after == (fromEnd ? 0.0 : answerScroll(tester).maxScrollExtent);
        expect(
          atEnd || (edge - fade).abs() < 1,
          isTrue,
          reason:
              '$row, answered: option $brought at $option sits $edge px '
              'inside the near edge of $view at offset $after; wanted the '
              '$fade px the edge fades over, or the end of the options',
        );
      });
    }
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
