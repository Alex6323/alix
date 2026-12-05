import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';
import 'support/review_card_host.dart';

const _shot = ValueKey('sheet-shot');
const _opener = ValueKey('sheet-opener');

const _paragraph =
    'A variable is a name for a place in memory. The compiler itself does '
    'not store the name: a name is a convenience for the programmer, easier '
    'to remember than a memory address.';

ReviewCardModel _card({
  List<String> prose = const [],
  List<ReviewCitationModel> citations = const [],
}) {
  const front = 'Why does a variable have a name?';
  const answer = 'For the programmer.';
  return ReviewCardModel(
    front: front,
    frontRuns: [run(front)],
    back: const [answer],
    backRuns: [
      [run(answer)],
    ],
    backUnits: [
      sentence([run(answer)]),
    ],
    answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
    reshaped: false,
    note: const [],
    images: const [],
    imagesBack: const [],
    citations: citations,
    topic: ['Variables and names', ...prose],
  );
}

List<String> _paragraphs(int count) => [
  for (var index = 0; index < count; index++) ...[
    if (index > 0) '',
    '${index + 1}. $_paragraph',
  ],
];

ReviewCitationModel _code(int lines) => ReviewCitationModel(
  locator: 'src:parser/canonical.rs:1-$lines',
  excerpt: ReviewExcerptModel(
    path: 'src/parser/canonical.rs',
    lines: [
      for (var number = 1; number <= lines; number++)
        ReviewExcerptLineModel(
          number: number,
          text: number % 5 == 0
              ? '    let fingerprint = content_fingerprint(&card.front, &card.back, line_$number);'
              : '    let line_$number = normalise(input_$number);',
        ),
    ],
    truncated: false,
    prose: false,
  ),
);

Future<void> _open(
  WidgetTester tester,
  void Function(BuildContext context) show,
) async {
  usePhoneScreen(tester);
  await tester.pumpWidget(
    RepaintBoundary(
      key: _shot,
      child: MaterialApp(
        key: UniqueKey(),
        debugShowCheckedModeBanner: false,
        theme: alixDark(),
        home: Scaffold(
          body: Builder(
            builder: (context) => Center(
              child: TextButton(
                key: _opener,
                onPressed: () => show(context),
                child: const Text('open'),
              ),
            ),
          ),
        ),
      ),
    ),
  );
  await tester.tap(find.byKey(_opener));
  await tester.pumpAndSettle();
}

Future<void> _openContext(WidgetTester tester, List<String> prose) =>
    _open(tester, (context) => showTopicSheet(context, _card(prose: prose)));

Future<void> _openSource(WidgetTester tester, int lines) => _open(
  tester,
  (context) => showHideSheet(
    context,
    citations: [_code(lines)],
    view: ReviewAnswerSheetView.source,
  ),
);

final _contextSheet = find.byType(ReviewHelpSheet);
final _sourceSheet = find.byKey(const ValueKey('source-sheet'));

Finder _hintIn(Finder sheet) => find.ancestor(
  of: sheet,
  matching: find.byType(ScrollWithMoreHint),
);

ScrollPosition _vertical(WidgetTester tester, Finder within) => tester
    .stateList<ScrollableState>(
      find.descendant(of: within, matching: find.byType(Scrollable)),
    )
    .firstWhere((state) => state.position.axis == Axis.vertical)
    .position;

double _hint(WidgetTester tester, Finder within) {
  final marks = find.descendant(
    of: within,
    matching: find.byKey(const ValueKey('more-below')),
  );
  if (marks.evaluate().isEmpty) return -1;
  return tester.widget<AnimatedOpacity>(marks).opacity;
}

Future<void> _shotTo(WidgetTester tester, String name) async {
  final dir = Platform.environment['ALIX_RENDER_DIR'];
  if (dir == null) return;
  await tester.pump(const Duration(milliseconds: 300));
  await tester.runAsync(() async {
    final boundary = tester.renderObject<RenderRepaintBoundary>(
      find.byKey(_shot),
    );
    final image = await boundary.toImage(pixelRatio: 3);
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    await File('$dir/$name.png').writeAsBytes(png!.buffer.asUint8List());
  });
}

void main() {
  setUpAll(loadAppFonts);

  testWidgets(
    'law: a context that continues below the sheet edge shows the '
    'more-below hint until it is scrolled to its end, and a short one never',
    (tester) async {
      await _openContext(tester, _paragraphs(12));
      final position = _vertical(tester, _contextSheet);
      final end = position.maxScrollExtent;
      expect(end, greaterThan(100), reason: 'fixture: the context overflows by $end');
      expect(
        _hint(tester, _contextSheet),
        1,
        reason: 'long context at its top: offset ${position.pixels} of $end',
      );
      await _shotTo(tester, 'context-long');

      position.jumpTo(end / 2);
      await tester.pumpAndSettle();
      expect(
        _hint(tester, _contextSheet),
        1,
        reason: 'long context part way: offset ${position.pixels} of $end',
      );

      position.jumpTo(end);
      await tester.pumpAndSettle();
      expect(
        _hint(tester, _contextSheet),
        0,
        reason: 'long context at its end: offset ${position.pixels} of $end',
      );
      await _shotTo(tester, 'context-long-scrolled-end');

      await _openContext(tester, _paragraphs(1));
      expect(
        _vertical(tester, _contextSheet).maxScrollExtent,
        0,
        reason: 'fixture: the short context does not scroll',
      );
      expect(_hint(tester, _contextSheet), 0, reason: 'short context: nothing is hidden');
      await _shotTo(tester, 'context-short');
    },
  );

  testWidgets(
    'law: a source that continues below the sheet edge shows the more-below '
    'hint until it is scrolled to its end, and a short one never, whatever '
    'its code does sideways',
    (tester) async {
      await _openSource(tester, 80);
      final sheet = _hintIn(_sourceSheet);
      expect(sheet, findsOneWidget, reason: 'the source scrolls inside the hint');
      final position = _vertical(tester, sheet);
      final end = position.maxScrollExtent;
      expect(end, greaterThan(100), reason: 'fixture: the source overflows by $end');
      expect(
        _hint(tester, sheet),
        1,
        reason: 'long source at its top: offset ${position.pixels} of $end',
      );
      await _shotTo(tester, 'source-long');

      final code = tester
          .state<ScrollableState>(
            find.descendant(
              of: find.byKey(const ValueKey('source-code')),
              matching: find.byType(Scrollable),
            ),
          )
          .position;
      expect(
        code.maxScrollExtent,
        greaterThan(20),
        reason: 'fixture: the code is wider than the sheet by ${code.maxScrollExtent}',
      );
      await tester.dragFrom(
        tester.getTopLeft(find.byKey(const ValueKey('source-code'))) +
            const Offset(160, 30),
        const Offset(-60, 0),
      );
      await tester.pumpAndSettle();
      expect(code.pixels, greaterThan(0), reason: 'the code still scrolls sideways');
      expect(position.pixels, 0, reason: 'a sideways drag leaves the sheet where it was');

      position.jumpTo(end);
      await tester.pumpAndSettle();
      expect(
        _hint(tester, sheet),
        0,
        reason: 'long source at its end: offset ${position.pixels} of $end',
      );
      final before = code.pixels;
      await tester.dragFrom(
        tester.getBottomLeft(find.byKey(const ValueKey('source-code'))) +
            const Offset(160, -30),
        const Offset(-40, 0),
      );
      await tester.pumpAndSettle();
      expect(
        (code.pixels > before, code.pixels < code.maxScrollExtent, _hint(tester, sheet)),
        (true, true, 0.0),
        reason:
            'long source at its end, its code moved sideways but not to its '
            'right edge (${code.pixels} of ${code.maxScrollExtent}): nothing is below',
      );

      await _openSource(tester, 3);
      final short = _hintIn(_sourceSheet);
      expect(short, findsOneWidget, reason: 'the short source sits inside the hint too');
      expect(
        _vertical(tester, short).maxScrollExtent,
        0,
        reason: 'fixture: the short source does not scroll down',
      );
      await tester.dragFrom(
        tester.getTopLeft(find.byKey(const ValueKey('source-code'))) +
            const Offset(160, 30),
        const Offset(-40, 0),
      );
      await tester.pumpAndSettle();
      final shortCode = tester
          .state<ScrollableState>(
            find.descendant(
              of: find.byKey(const ValueKey('source-code')),
              matching: find.byType(Scrollable),
            ),
          )
          .position;
      expect(
        (shortCode.pixels > 0, shortCode.pixels < shortCode.maxScrollExtent),
        (true, true),
        reason:
            'fixture: the short source is part way sideways: '
            '${shortCode.pixels} of ${shortCode.maxScrollExtent}',
      );
      expect(
        _hint(tester, short),
        0,
        reason: 'short source: wide code is not content below',
      );
    },
  );
}
