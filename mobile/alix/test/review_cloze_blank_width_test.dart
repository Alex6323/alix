// A cloze blank takes the room of the word it hides, so filling it, hiding
// it again and filling it once more move nothing. Driven through the real
// ReviewScreen on the real core.
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/shared/blank_pill.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';
import 'support/deck_fixture.dart';

const _sentence = 'A value is dropped when its owner goes out of scope.';

String _deck(List<String> hidden, {bool together = false}) => [
  '## Ownership',
  _sentence,
  for (final word in hidden)
    '<!-- blank: span ${together ? '[pair] ' : ''}hidden="$word" -->',
  '',
].join('\n');

final _blank = find.byWidgetPredicate(
  (widget) => widget is BlankPill && widget.asked && widget.wordWidth != null,
);
final _filled = find.byType(FilledBlank);
final _hide = find.byKey(const ValueKey('bar-hide'));

void main() {
  setUpAll(() async {
    await RustLib.init();
    await loadAppFonts();
  });

  Directory temp(String name) {
    final dir = Directory.systemTemp.createTempSync('alix-blank-width-$name-');
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  Future<void> pumpReview(WidgetTester tester, String deck) async {
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final root = temp('deck');
    final path = '${root.path}/facts.md';
    writeTestDeck(path, deck);
    final then = BigInt.from(
      DateTime.now().millisecondsSinceEpoch -
          const Duration(minutes: 10).inMilliseconds,
    );
    final session = ReviewSession.open(
      deckPath: path,
      rootDir: root.path,
      nowMs: then,
    );
    while (session.state(nowMs: then).introducing) {
      session.introduce(nowMs: then);
    }
    await tester.pumpWidget(
      RepaintBoundary(
        key: const ValueKey('shot'),
        child: MaterialApp(
          debugShowCheckedModeBanner: false,
          theme: alixDark(),
          home: ReviewScreen(
            key: ValueKey(root.path),
            deckPath: path,
            rootDir: root.path,
            depth: ReviewDepth.recall,
            supportDir: temp('support'),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  Future<void> render(WidgetTester tester, String name) async {
    final dir = Platform.environment['ALIX_RENDER_DIR'];
    if (dir == null) return;
    await tester.runAsync(() async {
      final boundary = tester.renderObject<RenderRepaintBoundary>(
        find.byKey(const ValueKey('shot')),
      );
      final image = await boundary.toImage(pixelRatio: 3);
      final png = await image.toByteData(format: ui.ImageByteFormat.png);
      await File('$dir/$name.png').writeAsBytes(png!.buffer.asUint8List());
    });
  }

  RenderParagraph sentence(WidgetTester tester) => tester
      .renderObject<RenderParagraph>(
        find
            .descendant(
              of: find.byKey(const ValueKey('question-region')),
              matching: find.textContaining('owner goes', findRichText: true),
            )
            .first,
      );

  /// The size of the sentence, then where its words from "owner" on sit.
  List<Object> layout(WidgetTester tester) {
    final paragraph = sentence(tester);
    final text = paragraph.text.toPlainText();
    final origin = paragraph.localToGlobal(Offset.zero);
    return [
      Size.copy(paragraph.size),
      for (final box in paragraph.getBoxesForSelection(
        TextSelection(
          baseOffset: text.indexOf('owner'),
          extentOffset: text.length,
        ),
      ))
        box.toRect().shift(origin),
    ];
  }

  List<Rect> rects(WidgetTester tester, Finder finder) => [
    for (final element in finder.evaluate())
      tester.getRect(find.byElementPredicate((found) => found == element)),
  ];

  for (final (name, hidden, together, slug) in [
    ('a short word', ['is'], false, 'short'),
    ('a long word', ['dropped when its'], false, 'long'),
    ('two blanks asked together', ['value', 'scope'], true, 'pair'),
  ]) {
    testWidgets('law: a cloze blank has the room of its word, at least eight '
        'characters, and the sentence stands the same hidden, revealed and '
        'hidden again: $name', (tester) async {
      await pumpReview(tester, _deck(hidden, together: together));

      expect(
        (_blank.evaluate().length, _filled.evaluate().length),
        (hidden.length, 0),
        reason: '$name, waiting: every asked blank is sized by its word',
      );
      final waiting = layout(tester);
      final blanks = rects(tester, _blank);
      await render(tester, '5-cloze-$slug-hidden');

      await tester.tap(find.text('Reveal'));
      await tester.pumpAndSettle();
      expect(
        (_blank.evaluate().length, _filled.evaluate().length),
        (0, hidden.length),
        reason: '$name, revealed: every blank shows its word',
      );
      expect(
        [layout(tester), rects(tester, _filled)],
        [waiting, blanks],
        reason: '$name, revealed: nothing moved against the hidden sentence',
      );
      for (final (index, element) in _filled.evaluate().indexed) {
        final box = tester.getRect(
          find.byElementPredicate((found) => found == element),
        );
        final word = find.descendant(
          of: find.byElementPredicate((found) => found == element),
          matching: find.byType(RichText),
        );
        final paragraph = tester.renderObject<RenderParagraph>(word);
        final shown = paragraph.text.toPlainText();
        final glyphs = paragraph
            .getBoxesForSelection(
              TextSelection(baseOffset: 0, extentOffset: shown.length),
            )
            .map((glyph) => glyph.toRect())
            .reduce((a, b) => a.expandToInclude(b))
            .shift(paragraph.localToGlobal(Offset.zero));
        expect(
          hidden,
          contains(shown),
          reason: '$name, blank $index: it shows one of the hidden words',
        );
        expect(
          (glyphs.center.dx - box.center.dx).abs(),
          lessThanOrEqualTo(0.5),
          reason: '$name, blank $index: "$shown" $glyphs is centred in $box',
        );
        expect(
          box.left < glyphs.left && glyphs.right < box.right,
          isTrue,
          reason: '$name, blank $index: "$shown" $glyphs is inside $box',
        );
        expect(
          (paragraph.size.height, box.height),
          (28.0, 28.0),
          reason:
              '$name, blank $index: "$shown" is one line of 1.2 em and the '
              'blank is as high',
        );
      }
      await render(tester, '5-cloze-$slug-revealed');

      await tester.tap(find.text('Got it'));
      await tester.pumpAndSettle();
      await tester.tap(_hide);
      await tester.pumpAndSettle();
      expect(
        [layout(tester), rects(tester, _blank)],
        [waiting, blanks],
        reason: '$name, hidden again: nothing moved',
      );
    });
  }

  testWidgets('a short word and a shorter one get the same, minimum, blank '
      'and a long word a wider one', (tester) async {
    final widths = <String, double>{};
    for (final word in ['is', 'its', 'dropped when its']) {
      await pumpReview(tester, _deck([word]));
      widths[word] = tester.getSize(_blank).width;
    }
    expect(widths['is'], widths['its'], reason: 'both at the minimum: $widths');
    expect(
      widths['dropped when its']!,
      greaterThan(widths['is']! + 40),
      reason: 'the long word widens its blank: $widths',
    );
  });

  testWidgets('a hidden text wider than a line keeps the plain blank and '
      'wraps as text once revealed', (tester) async {
    await pumpReview(
      tester,
      _deck(['dropped when its owner goes out of scope']),
    );
    expect(
      (_blank.evaluate().length, find.byType(BlankPill).evaluate().length),
      (0, 1),
      reason: 'waiting: the blank is the plain pill',
    );
    await tester.tap(find.text('Reveal'));
    await tester.pumpAndSettle();
    expect(_filled, findsNothing, reason: 'revealed: no one-line blank');
    expect(
      sentence(tester).size.height,
      greaterThan(60),
      reason: 'revealed: the sentence wraps',
    );
    expect(tester.takeException(), isNull);
    await render(tester, '5-cloze-too-wide-revealed');
  });
}
