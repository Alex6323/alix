import 'dart:ui' show Tristate;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart' show ReviewChip;
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';
import 'support/review_card_host.dart';

const _off = 'Pick an option first.';
const _options = ['London', 'Paris', 'Rome'];

ReviewCardModel _card() => ReviewCardModel(
  front: 'Which city is the capital of France?',
  frontRuns: [run('Which city is the capital of France?')],
  back: const ['Paris'],
  backRuns: const [[]],
  backUnits: const [],
  answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
  reshaped: false,
  note: const [],
  images: const [],
  imagesBack: const [],
);

void main() {
  setUpAll(loadAppFonts);

  testWidgets('a single-answer card: a tap selects one option and moves with '
      'the next tap, Check is off until a pick and then commits it, and a '
      'newly served card starts with no pick', (tester) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final chosen = <int>[];
    Widget host({int served = 0}) => reviewCardHost(
      reviewState(_card(), mode: ReviewMode.choice, choices: _options),
      attempt: attempt,
      served: served,
      onChoose: chosen.add,
    );
    await tester.pumpWidget(host());
    final tokens = Theme.of(tester.element(find.byType(Scaffold))).alix;
    final check = find.widgetWithText(ReviewChip, 'Check');

    List<int> selected() => [
      for (var index = 0; index < _options.length; index++)
        if ((tester
                    .widget<Container>(
                      find
                          .descendant(
                            of: find.byKey(ValueKey('option-$index')),
                            matching: find.byType(Container),
                          )
                          .first,
                    )
                    .decoration!
                as BoxDecoration)
                .border!
                .top
                .color ==
            tokens.text)
          index,
    ];
    bool checkOff() =>
        tester.getSemantics(check).flagsCollection.isEnabled == Tristate.isFalse;

    final handle = tester.ensureSemantics();
    expect(
      [selected(), checkOff()],
      [<int>[], true],
      reason: 'front, no pick: nothing selected, Check is off',
    );
    expect(
      tester.getSemantics(check),
      matchesSemantics(
        label: 'Check',
        hint: _off,
        isButton: true,
        hasEnabledState: true,
        isEnabled: false,
      ),
      reason: 'front, no pick: Check is announced as off, with why',
    );
    await tester.tap(check);
    await tester.pump();
    await tester.pumpAndSettle();
    expect(chosen, isEmpty, reason: 'tap on the off Check: nothing committed');
    final box = tester.getRect(
      find
          .ancestor(of: find.text(_off), matching: find.byType(DecoratedBox))
          .first,
    );
    expect(
      [find.byType(SnackBar).evaluate().length, box.bottom <= tester.getRect(check).top],
      [0, true],
      reason: 'tap on the off Check: no SnackBar, the reason in a box $box '
          'above the chip ${tester.getRect(check)}',
    );
    await renderShot(tester, '1-check-off');
    await tester.tapAt(const Offset(180, 60));
    await tester.pumpAndSettle();
    expect(find.text(_off), findsNothing, reason: 'tap elsewhere: box closed');

    await tester.tap(find.byKey(const ValueKey('option-0')));
    await tester.pump();
    expect(
      [chosen, selected(), checkOff()],
      [<int>[], [0], false],
      reason: 'tap on option 0: selected, not committed, Check is on',
    );

    await tester.tap(find.byKey(const ValueKey('option-2')));
    await tester.pump();
    expect(
      [chosen, selected()],
      [<int>[], [2]],
      reason: 'tap on option 2: the selection moves, still not committed',
    );
    await renderShot(tester, '2-check-on');

    await tester.tap(check);
    await tester.pump();
    expect(chosen, [2], reason: 'Check: the selected option is committed');

    await tester.pumpWidget(host(served: 1));
    expect(
      [selected(), checkOff()],
      [<int>[], true],
      reason: 'next served card: no pick carried over, Check is off',
    );
    handle.dispose();
  });

  testWidgets('law: a checked single-answer row speaks its verdict with its '
      'text, and the other rows speak their number and text only', (tester) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final handle = tester.ensureSemantics();
    String spoken(int index) =>
        tester.getSemantics(find.text(_options[index])).label;

    for (final (chosen, expected) in [
      (0, const ['Wrong\nLondon', 'Correct\nParis', '3\nRome']),
      (1, const ['1\nLondon', 'Correct\nParis', '3\nRome']),
    ]) {
      await tester.pumpWidget(
        reviewCardHost(
          reviewState(_card(), mode: ReviewMode.choice, choices: _options),
          attempt: attempt,
          choice: ReviewChoiceFeedbackModel(
            chosen: chosen,
            correct: 1,
            passed: chosen == 1,
          ),
        ),
      );
      expect(
        [for (final index in [0, 1, 2]) spoken(index)],
        expected,
        reason: 'picked $chosen, right 1: what each row speaks',
      );
    }
    handle.dispose();
  });
}
