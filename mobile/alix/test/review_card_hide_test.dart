import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';

const _front = 'What does `let` without `mut` give you in Rust?';
const _line1 = 'An immutable binding: the name cannot be reassigned.';
const _line2 = 'Shadow it with let instead.';
const _note = 'Immutability is the default so a reader knows a name keeps its value.';

InlineRunModel _run(String text, {bool code = false}) =>
    InlineRunModel(text: text, bold: false, italic: false, code: code);

ReviewCardModel _card() => ReviewCardModel(
  front: _front,
  frontRuns: [_run(_front)],
  back: const [_line1, _line2],
  backRuns: [
    [_run(_line1)],
    [_run('Shadow it with '), _run('let', code: true), _run(' instead.')],
  ],
  backUnits: [
    ReviewSentenceModel(text: _line1, runs: [_run(_line1)]),
    ReviewSentenceModel(
      text: _line2,
      runs: [_run('Shadow it with '), _run('let', code: true), _run(' instead.')],
    ),
  ],
  answerSteps: const [
    ReviewAnswerLineModel(backFrom: 0, backTo: 1),
    ReviewAnswerLineModel(backFrom: 1, backTo: 2),
  ],
  reshaped: false,
  note: [
    ReviewNoteModel(
      badge: ReviewBadge.note,
      units: [ReviewSentenceModel(text: _note, runs: [_run(_note)])],
    ),
  ],
  images: const [],
  imagesBack: const [],
);

ReviewStateModel _state({List<String>? choices}) => ReviewStateModel(
  card: _card(),
  mode: choices == null ? ReviewMode.flip : ReviewMode.choice,
  depth: ReviewDepth.recall,
  introducing: false,
  finished: false,
  remaining: 1,
  reviews: 0,
  passed: 0,
  failed: 0,
  introduced: 0,
  partial: 0,
  canRestart: false,
  dueLeft: 1,
  newLeft: 0,
  choices: choices,
  choiceRuns: choices?.map((text) => [_run(text)]).toList(),
);

class _Harness extends StatelessWidget {
  _Harness({
    required this.state,
    required this.revealed,
    required this.attempt,
    this.choice,
  });

  final ReviewStateModel state;
  final bool revealed;
  final TextEditingController attempt;
  final ReviewChoiceFeedbackModel? choice;
  final _answerKey = GlobalKey();

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      theme: alixDark(),
      home: Scaffold(
        body: ReviewCardView(
          state: state,
          revealed: revealed,
          revealedLines: 0,
          choice: choice,
          multiChoice: null,
          multiSelected: const {},
          checkFeedback: null,
          typelineChecked: const [],
          tickedKeypoints: const {},
          sketch: Sketch(),
          onSketchBegin: (_, _) {},
          onSketchExtend: (_) {},
          onSketchEnd: () {},
          onSketchTool: (_) {},
          onSketchUndo: () {},
          onSketchClear: () {},
          attemptOpen: false,
          attemptController: attempt,
          typedControllers: const [],
          serverLive: false,
          tutorCard: null,
          verdictGrade: ReviewGrade.pass,
          onChoose: (_) {},
          onToggleChoice: (_) {},
          onSubmitChoices: () {},
          onCheck: (_) {},
          onOpenAttempt: () {},
          onToggleKeypoint: (_) {},
          onReveal: () {},
          onRevealNextLine: () {},
          onIntroduce: () {},
          onGrade: (_) {},
          onOpenTutor: (_) {},
          onOpenTopic: (_) {},
          answerKey: _answerKey,
          onHide: (card) => showHideSheet(_answerKey.currentContext!),
        ),
      ),
    );
  }
}

final _barHide = find.byKey(const ValueKey('bar-hide'));
final _questionRegion = find.byKey(const ValueKey('question-region'));
final _answerRegion = find.byKey(const ValueKey('answer-region'));

Future<void> _pump(
  WidgetTester tester, {
  bool revealed = true,
  List<String>? choices,
  ReviewChoiceFeedbackModel? choice,
}) async {
  addTearDown(tester.view.reset);
  tester.view.physicalSize = const Size(1080, 2280);
  tester.view.devicePixelRatio = 3.0;
  final attempt = TextEditingController();
  addTearDown(attempt.dispose);
  await tester.pumpWidget(
    _Harness(
      state: _state(choices: choices),
      revealed: revealed,
      attempt: attempt,
      choice: choice,
    ),
  );
  await tester.pumpAndSettle();
}

final _hideSheet = find.byKey(const ValueKey('hide-sheet'));
final _hideClose = find.byKey(const ValueKey('hide-sheet-close'));

void main() {
  testWidgets(
    'law: Hide in the bar covers the answer with a sheet from the answer\'s top edge, the question stays visible, and the close mark shows the answer again',
    (tester) async {
      await _pump(tester);
      final answerTop = tester.getRect(_answerRegion).top;
      final question = tester.getRect(_questionRegion);

      await tester.tap(find.text('Partly'));
      await tester.pump();
      await tester.tap(_barHide);
      await tester.pumpAndSettle();

      expect(_hideSheet, findsOneWidget, reason: 'the glyph opened the hide sheet');
      final sheet = tester.getRect(_hideSheet);
      expect(
        (sheet.top - answerTop).abs(),
        lessThanOrEqualTo(1),
        reason: 'the sheet starts at the answer region\'s top edge: sheet=$sheet answer top=$answerTop',
      );
      expect(sheet.bottom, 760, reason: 'the sheet reaches the bottom of the screen');
      expect(question.bottom, lessThanOrEqualTo(sheet.top), reason: 'the question stays visible');
      expect(
        find.descendant(of: _hideSheet, matching: find.byIcon(Icons.visibility_off_outlined)),
        findsOneWidget,
        reason: 'the sheet shows the eye-off glyph',
      );
      expect(
        find.descendant(of: _hideSheet, matching: find.text('Hide')),
        findsOneWidget,
        reason: 'the header names the view',
      );
      expect(
        find.descendant(of: _hideSheet, matching: find.text(_line1)),
        findsNothing,
        reason: 'the sheet does not show the answer',
      );
      final close = tester.getRect(_hideClose);
      expect(
        [sheet.bottom - close.bottom <= 24, close.width >= sheet.width - 32, close.height >= 48],
        [true, true, true],
        reason: 'Close spans the sheet\'s bottom edge: sheet $sheet, button $close',
      );
      expect(
        find.descendant(of: _hideClose, matching: find.text('Close')),
        findsOneWidget,
        reason: 'the close button is labelled',
      );

      for (final (where, point) in [
        ('the sheet', sheet.center),
        ('the sheet\'s header', sheet.topCenter + const Offset(0, 30)),
        ('the question above the sheet', question.center),
      ]) {
        await tester.tapAt(point);
        await tester.pumpAndSettle();
        expect(_hideSheet, findsOneWidget, reason: 'a tap on $where leaves the sheet up');
      }

      await tester.tap(_hideClose);
      await tester.pumpAndSettle();
      expect(_hideSheet, findsNothing, reason: 'Close dismissed the sheet');
      expect(find.text(_line1), findsOneWidget, reason: 'the answer shows again');
    },
  );

  testWidgets('a swipe down on the hide sheet shows the answer again', (tester) async {
    await _pump(tester);
    await tester.tap(find.text('Partly'));
    await tester.pump();
    await tester.tap(_barHide);
    await tester.pumpAndSettle();
    await tester.fling(_hideSheet, const Offset(0, 300), 1500);
    await tester.pumpAndSettle();
    expect(_hideSheet, findsNothing, reason: 'the swipe dismissed the sheet');
  });

  testWidgets('a tap on the revealed answer does nothing', (tester) async {
    await _pump(tester);
    await tester.tap(find.text(_line1));
    await tester.pumpAndSettle();
    expect(_hideSheet, findsNothing);
  });

  testWidgets('Hide is not in the bar before the answer', (tester) async {
    await _pump(tester, revealed: false);
    expect(_barHide, findsNothing, reason: 'nothing to hide before the reveal');
    await _pump(tester, revealed: false, choices: ['a', 'b', 'c']);
    expect(_barHide, findsNothing, reason: 'nothing to hide before the pick');
  });

  testWidgets('Hide on a picked choice card covers the options', (tester) async {
    await _pump(
      tester,
      revealed: false,
      choices: ['alpha', 'beta', 'gamma'],
      choice: const ReviewChoiceFeedbackModel(chosen: 0, correct: 0, passed: true),
    );
    final options = tester.getRect(find.text('alpha'));
    await tester.tap(_barHide);
    await tester.pumpAndSettle();
    final sheet = tester.getRect(_hideSheet);
    expect(sheet.top, lessThanOrEqualTo(options.top), reason: 'the sheet starts above the first option');
    expect(sheet.bottom, 760, reason: 'the sheet reaches the bottom of the screen');
  });

  testWidgets('an answer scrolled under the top bar gives a sheet from the top bar down', (tester) async {
    addTearDown(tester.view.reset);
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    final answer = GlobalKey();
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: Scaffold(
          body: Stack(
            children: [
              Positioned(top: 10, left: 0, child: SizedBox(key: answer, width: 10, height: 10)),
            ],
          ),
        ),
      ),
    );
    showHideSheet(answer.currentContext!);
    await tester.pumpAndSettle();
    expect(tester.getRect(_hideSheet).top, kToolbarHeight, reason: 'never above the top bar\'s lower edge');
  });

  testWidgets('an answer below the fold still opens a usable Hide sheet', (tester) async {
    addTearDown(tester.view.reset);
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    final answer = GlobalKey();
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: Scaffold(
          body: Stack(
            clipBehavior: Clip.none,
            children: [
              Positioned(top: 900, left: 0, child: SizedBox(key: answer, width: 10, height: 10)),
            ],
          ),
        ),
      ),
    );

    showHideSheet(answer.currentContext!);
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull, reason: 'opening Hide does not crash');
    expect(_hideSheet, findsOneWidget, reason: 'the answer can be hidden');
    expect(
      tester.getRect(_hideSheet).top,
      600,
      reason: 'the sheet keeps its least height of 160 on a 760 high screen',
    );
  });

  testWidgets('an answer in the lower half is covered from its own top edge', (tester) async {
    addTearDown(tester.view.reset);
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    final answer = GlobalKey();
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: Scaffold(
          body: Stack(
            children: [
              Positioned(top: 450, left: 0, child: SizedBox(key: answer, width: 10, height: 10)),
            ],
          ),
        ),
      ),
    );

    showHideSheet(answer.currentContext!);
    await tester.pumpAndSettle();

    expect(
      tester.getRect(_hideSheet).top,
      450,
      reason: 'the sheet starts at the answer (450), not above it over the question',
    );
  });

  testWidgets('Hide still opens when the top bar is below the window midpoint', (tester) async {
    addTearDown(tester.view.reset);
    tester.view.physicalSize = const Size(1080, 510);
    tester.view.devicePixelRatio = 3.0;
    tester.view.padding = const FakeViewPadding(top: 90);
    final answer = GlobalKey();
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: Scaffold(
          body: Stack(
            children: [
              Positioned(top: 130, left: 0, child: SizedBox(key: answer, width: 10, height: 10)),
            ],
          ),
        ),
      ),
    );

    expect(
      () => showHideSheet(answer.currentContext!),
      returnsNormally,
      reason: 'the top-bar floor and midpoint cap cannot reverse the clamp range',
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull, reason: 'opening Hide does not crash');
    expect(_hideSheet, findsOneWidget, reason: 'the answer can be hidden');
    expect(
      tester.getRect(_hideSheet).top,
      greaterThanOrEqualTo(86),
      reason: 'the sheet begins below the status and top bars',
    );
  });
}
