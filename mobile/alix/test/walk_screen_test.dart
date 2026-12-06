import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart' show TopicSheet;
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/walk_screen.dart';

import 'support/count_rule.dart';
import 'support/deck_fixture.dart';

const _oneTopic =
    '# Capitals\nWhere the government sits.\n\n'
    '## capital of italy?\nRome\n\n'
    '## capital of spain?\nMadrid\n';

const _twoTopics =
    '# Capitals\nWhere the government sits.\n\n'
    '## capital of italy?\nRome\n\n'
    '## capital of spain?\nMadrid\n\n'
    '# Rivers\nWater that flows.\n\n'
    '## longest river?\nNile\n';

const _longTitle =
    'A deck title long enough that one phone app bar line cannot hold it';

const _titled = '---\ntitle: $_longTitle\n---\n## capital of italy?\nRome\n';

const _choice =
    '## capital of france?\n- [x] Paris\n- [ ] London\n- [ ] Berlin\n'
    '<!-- choices: single -->\n';

const _lines =
    '## how does a tide pool form?\nThe tide rises\nThe tide falls\n'
    'Water stays behind\n<!-- reveal: line -->\n';

const _hinted =
    '## capital of italy?\n'
    '> [!TIP]\n'
    '> a city on the Tiber\n\n'
    '---\n'
    'Rome\n';

void main() {
  setUpAll(() async => RustLib.init());

  final sheetTitle = find.byKey(const ValueKey('topic-sheet-title'));

  Future<void> pumpWalk(WidgetTester tester, String deck) async {
    final root = Directory.systemTemp.createTempSync('alix-walk-screen-');
    final support = Directory.systemTemp.createTempSync('alix-walk-support-');
    addTearDown(() {
      root.deleteSync(recursive: true);
      support.deleteSync(recursive: true);
    });
    writeTestDeck('${root.path}/walk.md', deck);
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: WalkScreen(
          key: ValueKey(root.path),
          deckPath: '${root.path}/walk.md',
          rootDir: root.path,
          supportDir: support,
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  Finder chip(String label) => find.widgetWithText(InkWell, label);

  Future<void> tap(WidgetTester tester, String label) async {
    expect(chip(label), findsOneWidget, reason: 'the $label chip is offered');
    await tester.ensureVisible(chip(label));
    await tester.tap(chip(label));
    await tester.pumpAndSettle();
  }

  Future<void> grade(WidgetTester tester, String label) async {
    await tap(tester, label);
    await tap(tester, 'Next');
  }

  final topicPage = find.byKey(const ValueKey('topic-page'));

  Future<bool> passTopicPageIfShown(WidgetTester tester) async {
    if (topicPage.evaluate().isEmpty) return false;
    expect(sheetTitle, findsNothing, reason: 'no sheet opens by itself');
    await tester.drag(
      find.descendant(
        of: topicPage,
        matching: find.byKey(const ValueKey('answer-region')),
      ),
      const Offset(0, -20000),
      warnIfMissed: false,
    );
    await tester.pumpAndSettle();
    await tap(tester, 'Next');
    return true;
  }

  Future<List<bool>> walkOnce(WidgetTester tester) async {
    final opened = <bool>[];
    while (chip('Next walk').evaluate().isEmpty) {
      opened.add(await passTopicPageIfShown(tester));
      final step = 'item ${opened.length}';
      expect(
        chip('Got it'),
        findsNothing,
        reason: '$step: no grade before the attempt',
      );
      await tap(tester, 'Reveal');
      expect(chip('Reveal'), findsNothing, reason: '$step: the answer is open');
      expect(chip('Missed it'), findsOneWidget, reason: '$step: Missed it');
      expect(chip('Partly'), findsOneWidget, reason: '$step: Partly');
      await grade(tester, 'Got it');
    }
    return opened;
  }

  testWidgets('law: a topic page shows on first contact in every walk, '
      'including the next walk of a one-topic deck', (tester) async {
    await pumpWalk(tester, _oneTopic);
    expect(find.text('2 left'), findsOneWidget, reason: 'open: two items left');
    expect(await walkOnce(tester), [true, false], reason: 'walk 1');
    expect(find.text('walked'), findsOneWidget, reason: 'done: tally row');
    expect(find.text('End of the deck.'), findsOneWidget, reason: 'done');
    await tap(tester, 'Next walk');
    expect(await walkOnce(tester), [true, false], reason: 'walk 2');

    await pumpWalk(tester, _twoTopics);
    expect(await walkOnce(tester), [
      true,
      false,
      true,
    ], reason: 'two topics: each shows its page on its first item');
  });

  testWidgets('the Context chip reopens the topic sheet in a walk', (
    tester,
  ) async {
    await pumpWalk(tester, _oneTopic);
    expect(await passTopicPageIfShown(tester), isTrue, reason: 'first contact');
    expect(
      find.byKey(const ValueKey('question-tap')),
      findsNothing,
      reason: 'the question is no tap target',
    );
    await tap(tester, 'Context');
    expect(sheetTitle, findsOneWidget, reason: 'the chip reopens it');
  });

  testWidgets('a walk offers a card hint on the question only', (tester) async {
    await pumpWalk(tester, _hinted);
    expect(chip('Hint'), findsOneWidget, reason: 'the question offers the hint');
    await tap(tester, 'Hint');
    expect(
      find.text('a city on the Tiber'),
      findsOneWidget,
      reason: 'the hint opens in its sheet',
    );
    Navigator.of(tester.element(find.text('a city on the Tiber'))).pop();
    await tester.pumpAndSettle();
    await tap(tester, 'Reveal');
    expect(find.byKey(const ValueKey('bar-hint')), findsNothing, reason: 'the answer phase has no hint');
  });

  testWidgets(
    'a next walk computes its own glyph offers instead of keeping the prior walk',
    (tester) async {
      await pumpWalk(
        tester,
        '## hinted?\n> [!TIP]\n> clue\n\n---\nanswer\n\n'
        '## plain?\nanswer\n',
      );
      final hint = find.byKey(const ValueKey('bar-hint'));
      expect(hint, findsOneWidget, reason: 'walk 1 contains a hinted card');

      await tap(tester, 'Reveal');
      await grade(tester, 'Got it');
      expect(
        hint,
        findsOneWidget,
        reason: 'walk 1 keeps its disabled slot on the plain card',
      );
      await tap(tester, 'Reveal');
      await grade(tester, 'Missed it');
      await tap(tester, 'Next walk');

      expect(find.text('plain?'), findsOneWidget, reason: 'only the missed card returns');
      expect(
        hint,
        findsNothing,
        reason: 'walk 2 contains no hinted card and starts a fresh sitting',
      );
    },
  );

  testWidgets('the topic sheet of a walk closes from its Close button', (
    tester,
  ) async {
    await pumpWalk(tester, _oneTopic);
    expect(await passTopicPageIfShown(tester), isTrue, reason: 'first contact');
    await tap(tester, 'Context');
    expect(sheetTitle, findsOneWidget, reason: 'Context opens the sheet');
    final closeMark = find.byKey(const ValueKey('topic-sheet-close'));
    expect(closeMark, findsOneWidget, reason: 'the sheet shows a Close button');
    await tester.tap(closeMark);
    await tester.pumpAndSettle();
    expect(sheetTitle, findsNothing, reason: 'Close dismissed the sheet');
  });

  testWidgets('a topic too long for the screen keeps the walk sheet below the status bar and its Close button on screen', (
    tester,
  ) async {
    addTearDown(tester.view.reset);
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    tester.view.padding = const FakeViewPadding(top: 24 * 3);
    final longProse = List.filled(60, 'Where the government sits and meets.').join('\n\n');
    await pumpWalk(tester, '# Capitals\n$longProse\n\n## capital of italy?\nRome\n');
    expect(await passTopicPageIfShown(tester), isTrue, reason: 'first contact');
    await tap(tester, 'Context');
    expect(sheetTitle, findsOneWidget, reason: 'Context opens the sheet');

    final toolbarTop = tester.getRect(find.byType(AppBar)).bottom - kToolbarHeight;
    final sheet = tester.getRect(find.byType(TopicSheet));
    final mark = tester.getRect(find.byKey(const ValueKey('topic-sheet-close')));
    expect(
      sheet.top,
      greaterThanOrEqualTo(toolbarTop),
      reason: 'the sheet stops at the walk header\'s top edge: sheet=$sheet header top=$toolbarTop',
    );
    expect(
      mark.bottom,
      lessThanOrEqualTo(sheet.bottom),
      reason: 'the Close button is inside the sheet: button=$mark sheet=$sheet',
    );
    expect(
      mark.top,
      greaterThan(sheet.center.dy),
      reason: 'the Close button is in the lower half: button=$mark sheet=$sheet',
    );
  });

  testWidgets('Hide in the bar covers the revealed answer in a walk, and its close mark shows it', (
    tester,
  ) async {
    await pumpWalk(tester, _oneTopic);
    await passTopicPageIfShown(tester);
    final barHide = find.byKey(const ValueKey('bar-hide'));
    final hideSheet = find.byKey(const ValueKey('hide-sheet'));
    expect(barHide, findsNothing, reason: 'nothing to hide before the reveal');
    await tap(tester, 'Reveal');
    await tap(tester, 'Got it');

    await tester.tap(barHide);
    await tester.pumpAndSettle();
    expect(hideSheet, findsOneWidget, reason: 'the glyph opened the hide sheet');
    await tester.tap(find.byKey(const ValueKey('hide-sheet-hide-view')));
    await tester.pumpAndSettle();
    expect(hideSheet, findsNothing, reason: 'the close mark dismissed it');
    expect(find.text('Rome'), findsOneWidget, reason: 'the answer shows again');
  });

  testWidgets('Skip in a walk serves the next item, and is dimmed on the last one', (
    tester,
  ) async {
    await pumpWalk(tester, '## One?\nA.\n\n## Two?\nB.\n');
    final skip = find.byKey(const ValueKey('bar-skip'));
    final first = find.text('One?').evaluate().isNotEmpty ? 'One?' : 'Two?';
    final second = first == 'One?' ? 'Two?' : 'One?';

    await tester.tap(skip);
    await tester.pumpAndSettle();
    expect(find.text(second), findsOneWidget, reason: 'skip served the other item');
    expect(find.text(first), findsNothing);

    await tap(tester, 'Reveal');
    await grade(tester, 'Got it');
    expect(find.text(first), findsOneWidget, reason: 'the skipped item returns last');
    expect(
      tester.widget<InkWell>(skip).onTap,
      isNull,
      reason: 'the last item has nowhere to go',
    );
  });

  testWidgets('after the answer a walk still offers Context, without a hint switch', (
    tester,
  ) async {
    await pumpWalk(
      tester,
      '# Capitals\nWhere the government sits.\n\n'
      '## capital of italy?\n> [!TIP]\n> a city on the Tiber\n\n---\nRome\n',
    );
    await passTopicPageIfShown(tester);
    await tap(tester, 'Reveal');
    await tap(tester, 'Got it');
    await tester.tap(find.byKey(const ValueKey('bar-context')));
    await tester.pumpAndSettle();
    expect(sheetTitle, findsOneWidget, reason: 'Context opens after the answer');
    expect(
      find.byKey(const ValueKey('review-help-mode-selector')),
      findsNothing,
      reason: 'no hints after the answer',
    );
    // The open sheet's barrier takes a real tap; call the handler itself.
    tester.widget<InkWell>(find.byKey(const ValueKey('bar-hide'))).onTap!();
    await tester.pumpAndSettle();
    expect(
      find.byKey(const ValueKey('hide-sheet')),
      findsNothing,
      reason: 'one sheet at a time',
    );
  });

  testWidgets('a choice item is answered by a pick and Check, then Next', (
    tester,
  ) async {
    await pumpWalk(tester, _choice);
    expect(
      (chip('Reveal').evaluate().length, chip('Next').evaluate().length),
      (0, 0),
      reason: 'front: a pick is the only way in',
    );
    await tester.tap(find.text('Paris'));
    await tester.pumpAndSettle();
    expect(chip('I guessed'), findsNothing, reason: 'picked: not committed');
    await tap(tester, 'Check');
    expect(chip('I guessed'), findsOneWidget, reason: 'correct pick: guess');
    expect(chip('Got it'), findsNothing, reason: 'correct pick: no trio');
    await tap(tester, 'Next');
    expect(find.text('WALK COMPLETE'), findsOneWidget, reason: 'done');
    expect(find.text('1'), findsOneWidget, reason: 'done: one item walked');
  });

  testWidgets('a wrong pick offers only Continue', (tester) async {
    await pumpWalk(tester, _choice);
    await tester.tap(find.text('London'));
    await tester.pumpAndSettle();
    await tap(tester, 'Check');
    expect(chip('Continue'), findsOneWidget, reason: 'wrong pick: Continue');
    for (final label in ['Next', 'I guessed', 'Got it']) {
      expect(chip(label), findsNothing, reason: 'wrong pick: no $label');
    }
    await tap(tester, 'Continue');
    expect(find.text('WALK COMPLETE'), findsOneWidget, reason: 'done');
  });

  testWidgets('a reveal: line item opens one line per press, then its grades', (
    tester,
  ) async {
    await pumpWalk(tester, _lines);
    final lines = ['The tide rises', 'The tide falls', 'Water stays behind'];
    for (var press = 1; press <= lines.length; press++) {
      await tap(tester, press == 1 ? 'Reveal' : 'Reveal next');
      for (var line = 0; line < lines.length; line++) {
        expect(
          find.text(lines[line]),
          line < press ? findsOneWidget : findsNothing,
          reason: 'press $press: line ${line + 1} shown only once reached',
        );
      }
      expect(
        chip('Got it'),
        press == lines.length ? findsOneWidget : findsNothing,
        reason: 'press $press: the grades only after the last line',
      );
    }
    await grade(tester, 'Got it');
    expect(find.text('WALK COMPLETE'), findsOneWidget, reason: 'done');
  });

  testWidgets('law: the bar names the deck on one truncated line and no '
      'step shows a mode tag', (tester) async {
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await pumpWalk(tester, _titled);
    final title = find.byKey(const ValueKey('walk-title'));
    for (final step in ['front', 'answer', 'done']) {
      expect(
        tester.widget<Text>(title).data,
        _longTitle,
        reason: '$step: the bar carries the deck title',
      );
      final paragraph = tester.renderObject<RenderParagraph>(
        find.descendant(of: title, matching: find.byType(RichText)),
      );
      expect(
        (paragraph.maxLines, paragraph.didExceedMaxLines),
        (1, true),
        reason: '$step: the long title is cut to one line, not wrapped',
      );
      expectCountRule(tester, title, step);
      if (step == 'front') await tap(tester, 'Reveal');
      if (step == 'answer') await grade(tester, 'Got it');
    }
  });
}
