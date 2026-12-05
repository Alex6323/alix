// The Source sheet's header on a cited card names the file as the deck's
// locator writes it, and a path too long for the line keeps its file name;
// a tap on the header shows the whole path.
// Driven through the real WalkScreen and ReviewScreen on the real core.
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/walk_screen.dart';

import 'support/app_fonts.dart';
import 'support/deck_fixture.dart';
import 'support/review_card_host.dart' show renderShot;

const _short = 'tutorial-sample.py';
const _long = 'examples/python/greetings/international/tutorial-sample.py';

String _deck(String cited) =>
    '---\ncite:\n  - sample: .\n---\n'
    '## What does `greet("Ada")` return?\n'
    '`"Hello, Ada."`\n'
    '<!-- at: sample:$cited:1-6 fingerprint: 4mq22e5ymt2n0 -->\n';

enum _Surface { review, walk }

void main() {
  late String sample;

  setUpAll(() async {
    await RustLib.init();
    await loadAppFonts();
    sample = File('../../assets/decks/tutorial-sample.py').readAsStringSync();
  });

  Directory temp(String name) {
    final dir = Directory.systemTemp.createTempSync('alix-source-header-$name-');
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  for (final surface in _Surface.values) {
    for (final cited in const [_short, _long]) {
      testWidgets(
        '${surface.name}: the Source header for $cited is the cited path with '
        'its file name in view',
        (tester) async {
          tester.view.physicalSize = const Size(1080, 2280);
          tester.view.devicePixelRatio = 3;
          addTearDown(tester.view.reset);
          final root = temp(surface.name);
          File('${root.path}/$cited')
            ..parent.createSync(recursive: true)
            ..writeAsStringSync(sample);
          final deck = '${root.path}/facts.md';
          writeTestDeck(deck, _deck(cited));
          if (surface == _Surface.review) {
            final then = BigInt.from(
              DateTime.now().millisecondsSinceEpoch -
                  const Duration(minutes: 10).inMilliseconds,
            );
            final session = ReviewSession.open(
              deckPath: deck,
              rootDir: root.path,
              nowMs: then,
            );
            while (session.state(nowMs: then).introducing) {
              session.introduce(nowMs: then);
            }
          }
          await tester.pumpWidget(
            RepaintBoundary(
              key: const ValueKey('shot'),
              child: MaterialApp(
                debugShowCheckedModeBanner: false,
                theme: alixDark(),
                home: switch (surface) {
                  _Surface.review => ReviewScreen(
                    key: ValueKey(root.path),
                    deckPath: deck,
                    rootDir: root.path,
                    depth: ReviewDepth.recall,
                    supportDir: temp('support'),
                  ),
                  _Surface.walk => WalkScreen(
                    key: ValueKey(root.path),
                    deckPath: deck,
                    rootDir: root.path,
                    supportDir: temp('support'),
                  ),
                },
              ),
            ),
          );
          await tester.pumpAndSettle();
          await tester.tap(find.text('Reveal'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Partly'));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const ValueKey('bar-source')));
          await tester.pumpAndSettle();

          final header = find.byKey(const ValueKey('source-path'));
          expect(
            header,
            findsOneWidget,
            reason: '${surface.name} $cited: the Source sheet has a path header',
          );
          final text = find.descendant(of: header, matching: find.byType(Text));
          final shown = tester.widget<Text>(text).data!;
          expect(
            shown.contains(root.path),
            isFalse,
            reason:
                '${surface.name} $cited: the header "$shown" carries the '
                'device folder ${root.path}',
          );
          expect(
            shown.endsWith(_short),
            isTrue,
            reason:
                '${surface.name} $cited: the header "$shown" does not end '
                'with the file name $_short',
          );
          final box = tester.getSize(header);
          final needed = tester
              .renderObject<RenderParagraph>(
                find.descendant(of: text, matching: find.byType(RichText)),
              )
              .getMaxIntrinsicWidth(double.infinity);
          expect(
            needed,
            lessThanOrEqualTo(box.width),
            reason:
                '${surface.name} $cited: "$shown" needs $needed px and is '
                'clipped in a ${box.width} px header',
          );
          if (cited == _short) {
            expect(
              shown,
              _short,
              reason: '${surface.name}: a path that fits is shown whole',
            );
          } else {
            expect(
              shown.startsWith('…') && cited.endsWith(shown.substring(1)),
              isTrue,
              reason:
                  '${surface.name}: the long path is cut from the left, got '
                  '"$shown" for $cited',
            );
            final next = cited.substring(cited.length - shown.length);
            final wider = TextPainter(
              text: TextSpan(
                text: '…$next',
                style: tester
                    .widget<RichText>(
                      find.descendant(of: text, matching: find.byType(RichText)),
                    )
                    .text
                    .style,
              ),
              maxLines: 1,
              textDirection: TextDirection.ltr,
            )..layout();
            expect(
              wider.width,
              greaterThan(box.width),
              reason:
                  '${surface.name}: one more character ("…$next", '
                  '${wider.width} px) would still fit ${box.width} px',
            );
          }

          final at = '${surface.name} $cited';
          final whole = find.descendant(
            of: find.byWidgetPredicate(
              (widget) => widget.runtimeType.toString() == '_TooltipBox',
            ),
            matching: find.byType(RichText),
          );
          expect(whole, findsNothing, reason: '$at: no box before a tap');
          await tester.tap(header);
          await tester.pumpAndSettle();
          expect(whole, findsOneWidget, reason: '$at, tapped: the box shows');
          final paragraph = tester.renderObject<RenderParagraph>(whole);
          final screen = tester.getRect(find.byType(MaterialApp));
          final shownBox = tester.getRect(whole);
          expect(
            (paragraph.text.toPlainText(), paragraph.didExceedMaxLines),
            (cited, false),
            reason: '$at, tapped: the box holds the whole cited path',
          );
          expect(
            screen.left <= shownBox.left && shownBox.right <= screen.right,
            isTrue,
            reason: '$at, tapped: the box $shownBox lies inside $screen',
          );
          if (cited == _long) {
            expect(
              paragraph
                  .getBoxesForSelection(
                    TextSelection(baseOffset: 0, extentOffset: cited.length),
                  )
                  .map((line) => line.top)
                  .toSet()
                  .length,
              greaterThan(1),
              reason: '$at, tapped: the long path wraps inside the box',
            );
          }
          await renderShot(
            tester,
            '7-source-path-${surface.name}-'
            '${cited == _long ? 'long' : 'short'}',
          );

          await tester.tapAt(screen.center);
          await tester.pumpAndSettle();
          expect(whole, findsNothing, reason: '$at: a tap outside closes it');
        },
      );
    }
  }
}
