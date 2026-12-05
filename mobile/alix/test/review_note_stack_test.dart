import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/notes_sheet.dart';
import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/shared/inline_runs.dart';
import 'package:alix_mobile/theme.dart';

ReviewNoteModel _note(String text, {ReviewBadge badge = ReviewBadge.note}) =>
    ReviewNoteModel(
  badge: badge,
  units: [
    ReviewSentenceModel(
      text: text,
      runs: [
        InlineRunModel(text: text, bold: false, italic: false, code: false),
      ],
    ),
  ],
);

Widget _card(
  List<ReviewNoteModel> notes,
  TextEditingController attempt, {
  List<ReviewContentUnitModel>? frontUnits,
  ThemeData? theme,
}) {
  final card = ReviewCardModel(
    front: 'Question',
    frontRuns: const [],
    frontUnits: frontUnits,
    back: const ['Answer'],
    backRuns: const [[]],
    backUnits: const [],
    answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
    reshaped: false,
    note: notes,
    images: const [],
    imagesBack: const [],
  );
  final state = ReviewStateModel(
    card: card,
    mode: ReviewMode.flip,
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
  );
  return MaterialApp(
    theme: theme ?? alixDark(),
    home: Scaffold(
      body: ReviewCardView(
        state: state,
        revealed: true,
        revealedLines: 0,
        choice: null,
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
      ),
    ),
  );
}

Widget _sheet(List<ReviewNoteModel> notes, {ThemeData? theme}) => MaterialApp(
  theme: theme ?? alixDark(),
  home: Scaffold(body: NotesSheet(notes: notes)),
);

List<Decoration> _decorations(String body) => [
  for (final element
      in find
          .ancestor(
            of: find.text(body),
            matching: find.descendant(
              of: find.byKey(const ValueKey('notes-sheet-list')),
              matching: find.byType(Container),
            ),
          )
          .evaluate())
    ?(element.widget as Container).decoration,
];

void main() {
  testWidgets('each note shows one at a time in authored order', (
    tester,
  ) async {
    await tester.pumpWidget(
      _sheet([
        _note('First.', badge: ReviewBadge.warning),
        _note('Second.'),
      ]),
    );

    expect(find.text('First.'), findsOneWidget, reason: 'the first note opens');
    expect(find.text('Second.'), findsNothing, reason: 'the second waits for its tab');
    await tester.tap(find.byKey(const ValueKey('notes-tab-1')));
    await tester.pump();
    expect(find.text('First.'), findsNothing, reason: 'the first note made room');
    expect(find.text('Second.'), findsOneWidget, reason: 'the second note shows');
  });

  testWidgets('a quotation inside a note uses the note prose alignment', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const quoted = 'A quoted passage.';
    final note = ReviewNoteModel(
      badge: ReviewBadge.note,
      units: [
        ReviewQuoteModel([
          ReviewSentenceModel(
            text: quoted,
            runs: [
              InlineRunModel(
                text: quoted,
                bold: false,
                italic: false,
                code: false,
              ),
            ],
          ),
        ]),
      ],
    );

    await tester.pumpWidget(_sheet([note]));

    final runs = tester.widget<InlineRuns>(
      find
          .ancestor(of: find.text(quoted), matching: find.byType(InlineRuns))
          .first,
    );
    expect(runs.textAlign, TextAlign.start);
  });

  testWidgets('a checklist inside a note uses the note prose alignment', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const itemText = 'A checklist item that belongs to the authored note.';
    final note = ReviewNoteModel(
      badge: ReviewBadge.note,
      units: [
        ReviewChecklistModel([
          ReviewChecklistItemModel(
            checked: true,
            text: itemText,
            runs: const [
              InlineRunModel(
                text: itemText,
                bold: false,
                italic: false,
                code: false,
              ),
            ],
          ),
        ]),
      ],
    );

    await tester.pumpWidget(_sheet([note]));

    final runs = tester.widget<InlineRuns>(
      find
          .ancestor(of: find.text(itemText), matching: find.byType(InlineRuns))
          .first,
    );
    expect(runs.textAlign, TextAlign.start);
  });

  testWidgets('a checklist on the centred question keeps its rows at the start', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const itemText = 'A checklist item that belongs to the question.';

    await tester.pumpWidget(
      _card(
        const [],
        attempt,
        frontUnits: [
          ReviewChecklistModel([
            ReviewChecklistItemModel(
              checked: false,
              text: itemText,
              runs: const [
                InlineRunModel(
                  text: itemText,
                  bold: false,
                  italic: false,
                  code: false,
                ),
              ],
            ),
          ]),
        ],
      ),
    );

    final runs = tester.widget<InlineRuns>(
      find
          .ancestor(of: find.text(itemText), matching: find.byType(InlineRuns))
          .first,
    );
    expect(runs.textAlign, TextAlign.start);
  });

  testWidgets('a quotation on the question sets its prose at the start', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const quoted = 'A quoted passage that belongs to the question.';

    await tester.pumpWidget(
      _card(
        const [],
        attempt,
        frontUnits: [
          ReviewQuoteModel([
            ReviewSentenceModel(
              text: quoted,
              runs: [
                InlineRunModel(
                  text: quoted,
                  bold: false,
                  italic: false,
                  code: false,
                ),
              ],
            ),
          ]),
        ],
      ),
    );

    final runs = tester.widget<InlineRuns>(
      find
          .ancestor(of: find.text(quoted), matching: find.byType(InlineRuns))
          .first,
    );
    expect(runs.textAlign, TextAlign.start);
  });

  testWidgets('a checklist nested in a question quotation stays left aligned', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const itemText =
        'A checklist item inside the quoted question that wraps across more '
        'than one line on a phone-sized review card.';

    await tester.pumpWidget(
      _card(
        const [],
        attempt,
        frontUnits: [
          ReviewQuoteModel([
            ReviewChecklistModel([
              ReviewChecklistItemModel(
                checked: false,
                text: itemText,
                runs: const [
                  InlineRunModel(
                    text: itemText,
                    bold: false,
                    italic: false,
                    code: false,
                  ),
                ],
              ),
            ]),
          ]),
        ],
      ),
    );

    final runs = tester.widget<InlineRuns>(
      find
          .ancestor(of: find.text(itemText), matching: find.byType(InlineRuns))
          .first,
    );
    expect(runs.textAlign, TextAlign.start);
  });

  testWidgets('a sentence in nested question quotations stays at the start', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const quoted = 'A sentence inside two quotations on the question.';

    await tester.pumpWidget(
      _card(
        const [],
        attempt,
        frontUnits: [
          ReviewQuoteModel([
            ReviewQuoteModel([
              ReviewSentenceModel(
                text: quoted,
                runs: const [
                  InlineRunModel(
                    text: quoted,
                    bold: false,
                    italic: false,
                    code: false,
                  ),
                ],
              ),
            ]),
          ]),
        ],
      ),
    );

    final runs = tester.widget<InlineRuns>(
      find
          .ancestor(of: find.text(quoted), matching: find.byType(InlineRuns))
          .first,
    );
    expect(runs.textAlign, TextAlign.start);
  });

  testWidgets('a checklist in nested question quotations stays left aligned', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const itemText = 'A checklist item inside two quotations on the question.';

    await tester.pumpWidget(
      _card(
        const [],
        attempt,
        frontUnits: [
          ReviewQuoteModel([
            ReviewQuoteModel([
              ReviewChecklistModel([
                ReviewChecklistItemModel(
                  checked: false,
                  text: itemText,
                  runs: const [
                    InlineRunModel(
                      text: itemText,
                      bold: false,
                      italic: false,
                      code: false,
                    ),
                  ],
                ),
              ]),
            ]),
          ]),
        ],
      ),
    );

    final runs = tester.widget<InlineRuns>(
      find
          .ancestor(of: find.text(itemText), matching: find.byType(InlineRuns))
          .first,
    );
    expect(runs.textAlign, TextAlign.start);
  });

  testWidgets('note prose is ragged right at every width and text scale', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    addTearDown(() => tester.binding.setSurfaceSize(null));
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    const body = 'A note long enough to be prose.';

    const rows = [
      (width: 800.0, scale: 1.0),
      (width: 415.0, scale: 1.0),
      (width: 360.0, scale: 1.0),
      (width: 800.0, scale: 1.5),
    ];
    for (final row in rows) {
      await tester.binding.setSurfaceSize(Size(row.width, 800));
      tester.platformDispatcher.textScaleFactorTestValue = row.scale;
      await tester.pumpWidget(
        _sheet([_note(body, badge: ReviewBadge.note)]),
      );

      final runs = tester.widget<InlineRuns>(
        find
            .ancestor(of: find.text(body), matching: find.byType(InlineRuns))
            .first,
      );
      expect(
        runs.textAlign,
        TextAlign.start,
        reason: 'surface ${row.width} at text scale ${row.scale}',
      );
    }
  });

  testWidgets('every badge paints its GitHub colour on the title of its note', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const sets = {
      Brightness.dark: {
        ReviewBadge.note: Color(0xFF4493F8),
        ReviewBadge.tip: Color(0xFF3FB950),
        ReviewBadge.important: Color(0xFFAB7DF8),
        ReviewBadge.warning: Color(0xFFD29922),
        ReviewBadge.caution: Color(0xFFF85149),
      },
      Brightness.light: {
        ReviewBadge.note: Color(0xFF0969DA),
        ReviewBadge.tip: Color(0xFF1A7F37),
        ReviewBadge.important: Color(0xFF8250DF),
        ReviewBadge.warning: Color(0xFF9A6700),
        ReviewBadge.caution: Color(0xFFCF222E),
      },
    };

    for (final MapEntry(key: brightness, value: colours) in sets.entries) {
      final theme = brightness == Brightness.dark ? alixDark() : alixLight();
      for (final badge in ReviewBadge.values) {
        await tester.pumpWidget(
          _sheet([_note('Body.', badge: badge)], theme: theme),
        );
        // MaterialApp animates a theme change over several frames.
        await tester.pumpAndSettle();
        final title = tester.widget<Text>(
          find.byKey(const ValueKey('notes-sheet-title')),
        );
        expect(
          (title.data, title.style!.color),
          (noteBadgeTitle(badge), colours[badge]),
          reason: '$brightness $badge: the title names the kind in its colour',
        );
        expect(
          find.text(badge.name.toUpperCase()),
          findsNothing,
          reason: '$brightness $badge: no badge word above the text',
        );
        expect(
          _decorations('Body.'),
          isEmpty,
          reason: '$brightness $badge: no bar at the note',
        );
      }
    }
  });

  testWidgets('a note carries no box, no wash and no bar', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);

    await tester.pumpWidget(_sheet([_note('A table column.')]));

    expect(find.text('A table column.'), findsOneWidget, reason: 'the note');
    expect(
      _decorations('A table column.'),
      isEmpty,
      reason: 'no box, no wash and no bar around the note',
    );
  });
}
