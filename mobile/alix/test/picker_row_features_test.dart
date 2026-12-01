// T5.1a widget tests: the picker row's per-row interaction/visual changes
// (the launch sheet, workspace icons, the exam-due marker). Driven against
// the REAL embedded core, mirroring bridge_test.dart's own fixtures/pattern
// (RustLib.init in setUpAll; real deck files on disk; backdating instead of
// sleeping for anything that needs the introduction cooldown behind it).
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/exam_screen.dart';
import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/picker/tree_guides.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/src/rust/api/exam.dart' as exam_bridge;
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/trace_screen.dart';

import 'support/deck_fixture.dart';
import 'support/picker_listing.dart';

/// The real alix wordmark emblem (assets/alix.svg), reused verbatim so the
/// fixture is a known-good SVG rather than a hand-invented one.
const _svgIcon = '''
<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <g transform="translate(256 256) scale(1.4) translate(-340 -157.5)" fill="none" stroke="#c2410c" stroke-width="20" stroke-linecap="round" stroke-linejoin="round">
    <path d="M 246 138 C 261.5 138 274 151.4 274 168 C 274 184.6 261.5 198 246 198 C 230.5 198 218 184.6 218 168 C 218 151.4 230.5 138 246 138 Z  M 276 138 L 276 202"/><path d="M 322 113 L 322 202"/><path d="M 368 138 L 368 202"/><path d="M 414 138 L 462 202 M 462 138 L 414 202"/>
    <circle cx="368" cy="112" r="9" fill="#c2410c" stroke="none"/>
  </g>
</svg>
''';

/// A minimal, valid 1x1 PNG (the smallest well-formed PNG byte sequence), so
/// a raster workspace icon decodes cleanly instead of throwing mid-test.
final _pngIcon = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk'
  '+A8AAQUBAScY42YAAAAASUVORK5CYII=',
);

void main() {
  setUp(answerPathProvider);
  setUpAll(() async => RustLib.init());

  Directory tempRoot(String prefix) {
    final dir = Directory.systemTemp.createTempSync(prefix);
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  group('item 10: the launch sheet', () {
    /// A deck introduced and backdated ten minutes (past the 5-min introduction
    /// cooldown), so a real "now" open serves it as a genuine due review
    /// rather than the introduction flow, where the picked depth cannot show
    /// through (a new card looks the same at any depth).
    Directory dueDeckRoot() {
      final root = tempRoot('alix-picker-depth-');
      final deck = '${root.path}/d.md';
      writeTestDeck(
        deck,
        '---\ntitle: D\n---\n## capital of testland?\nTestville\n',
      );
      final backdated = BigInt.from(
        DateTime.now().millisecondsSinceEpoch - 600000,
      );
      ReviewSession.open(
        deckPath: deck,
        rootDir: root.path,
        nowMs: backdated,
      ).introduce(nowMs: backdated);
      return root;
    }

    Future<void> pumpPicker(WidgetTester tester, Directory root) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: alixDark(),
          home: PickerScreen(root: root.path),
        ),
      );
      await settlePicker(tester);
    }

    testWidgets('an unloadable deck is diagnostic and refuses the launch sheet',
        (tester) async {
      final root = tempRoot('alix-picker-load-error-');
      writeTestDeck(
        '${root.path}/broken.md',
        '## front\nanswer\n<!-- blank: span hidden="missing" -->\n',
      );

      await pumpPicker(tester, root);

      expect(find.text('broken'), findsOneWidget);
      expect(find.text('error'), findsOneWidget);
      await tester.tap(find.text('broken'));
      await tester.pumpAndSettle();

      for (final launch in ['Recognize', 'Recall', 'Reconstruct', 'Walk']) {
        expect(
          find.text(launch),
          findsNothing,
          reason: 'the diagnostic row must not offer $launch',
        );
      }
      expect(find.byType(PickerScreen), findsOneWidget);
    });

    testWidgets(
      'a tap on a deck row opens the launch sheet, and the picked depth '
      'opens the review',
      (tester) async {
        await pumpPicker(tester, dueDeckRoot());

        await tester.tap(find.text('D').first);
        await tester.pumpAndSettle();

        expect(
          find.byType(ReviewScreen),
          findsNothing,
          reason: 'the tap opens the sheet, not a session',
        );
        for (final launch in ['Recognize', 'Recall', 'Reconstruct', 'Walk']) {
          expect(
            find.text(launch),
            findsOneWidget,
            reason: 'sheet offers $launch',
          );
        }

        await tester.tap(find.text('Reconstruct'));
        await tester.pumpAndSettle();

        final screen = tester.widget<ReviewScreen>(find.byType(ReviewScreen));
        expect(screen.depth, ReviewDepth.reconstruct);
        expect(
          find.widgetWithText(InkWell, 'Submit'),
          findsOneWidget,
          reason: 'Reconstruct on a one-line answer is a typed check',
        );
      },
    );

    testWidgets('the launch sheet marks no depth as the last one used', (
      tester,
    ) async {
      await pumpPicker(tester, dueDeckRoot());

      await tester.tap(find.text('D').first);
      await tester.pumpAndSettle();

      expect(find.text('Recall'), findsOneWidget);
      expect(find.byIcon(Icons.check), findsNothing);
    });

    testWidgets('every row kind answers tap and long-press with its own '
        'destination', (tester) async {
      final root = dueDeckRoot();
      Directory('${root.path}/ws/decks').createSync(recursive: true);
      File('${root.path}/ws/alix.toml').writeAsStringSync('title = "Ws"\n');
      writeTestDeck('${root.path}/ws/decks/m.md', '## q\na\n');
      File('${root.path}/source.txt').writeAsStringSync('alpha\nbeta\n');
      writeTestDeck(
        '${root.path}/t.md',
        '---\n'
            'trace: a picker-launched trace\n'
            'cite:\n'
            '  - src: .\n'
            'title: T\n'
            '---\n'
            '## Predict\n'
            'it reads line one\n'
            '<!-- at: src:source.txt:1 -->\n',
      );
      final launchSheet = find.text('Reconstruct');
      final deadlineSheet = find.text('Ready by…');
      final drilledIn = find.byType(PickerScreen, skipOffstage: false);
      final trace = find.byType(TraceSessionScreen);
      final cases = <(String, String, Finder?)>[
        ('D', 'tap', launchSheet),
        ('D', 'long-press', null),
        ('Ws', 'tap', drilledIn),
        ('Ws', 'long-press', null),
        ('T', 'tap', trace),
        ('T', 'long-press', trace),
      ];

      for (final (row, gesture, destination) in cases) {
        await tester.pumpWidget(const SizedBox.shrink());
        await pumpPicker(tester, root);
        final target = find.text(row).first;
        if (gesture == 'tap') {
          await tester.tap(target);
        } else {
          await tester.longPress(target);
        }
        await tester.pumpAndSettle();

        final step = '$gesture on $row';
        expect(
          find.byType(ReviewScreen),
          findsNothing,
          reason: '$step opens no review',
        );
        if (destination == drilledIn) {
          expect(drilledIn, findsNWidgets(2), reason: '$step drills in');
        } else if (destination != null) {
          expect(destination, findsOneWidget, reason: '$step reaches it');
        } else {
          for (final elsewhere in [launchSheet, deadlineSheet, trace]) {
            expect(elsewhere, findsNothing, reason: '$step opens nothing');
          }
          expect(drilledIn, findsOneWidget, reason: '$step stays put');
        }
      }
    });

    testWidgets('the cram switch followed by a depth opens a crammed session', (
      tester,
    ) async {
      await pumpPicker(tester, dueDeckRoot());

      await tester.tap(find.text('D').first);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Cram'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Recall'));
      await tester.pumpAndSettle();

      expect(
        tester.widget<ReviewScreen>(find.byType(ReviewScreen)).cram,
        isTrue,
      );
    });

    testWidgets('the skip-introduction switch followed by a depth opens a '
        'session that skips it', (tester) async {
      await pumpPicker(tester, dueDeckRoot());

      await tester.tap(find.text('D').first);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Skip introduction'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Recall'));
      await tester.pumpAndSettle();

      final screen = tester.widget<ReviewScreen>(find.byType(ReviewScreen));
      expect(screen.skipIntroduction, isTrue);
      expect(screen.cram, isFalse, reason: 'the two switches are independent');
    });

    testWidgets(
      'the cram switch does not outlive a dismissed sheet: the next launch '
      'is a plain session',
      (tester) async {
        await pumpPicker(tester, dueDeckRoot());

        await tester.tap(find.text('D').first);
        await tester.pumpAndSettle();
        await tester.tap(find.text('Cram'));
        await tester.pumpAndSettle();
        await tester.tapAt(const Offset(10, 10));
        await tester.pumpAndSettle();
        await tester.tap(find.text('D').first);
        await tester.pumpAndSettle();
        await tester.tap(find.text('Recall'));
        await tester.pumpAndSettle();

        final screen = tester.widget<ReviewScreen>(find.byType(ReviewScreen));
        expect(screen.cram, isFalse);
        expect(screen.skipIntroduction, isFalse);
      },
    );
  });

  group('item 11: workspace icons', () {
    Directory iconRoot() {
      final root = tempRoot('alix-picker-icons-');
      Directory('${root.path}/wsSvg/decks').createSync(recursive: true);
      File('${root.path}/wsSvg/alix.toml').writeAsStringSync('title = "WsSvg"\n');
      Directory('${root.path}/wsSvg/assets').createSync();
      File('${root.path}/wsSvg/assets/icon.svg').writeAsStringSync(_svgIcon);
      writeTestDeck('${root.path}/wsSvg/decks/m.md', '## q\na\n');

      Directory('${root.path}/wsPng/decks').createSync(recursive: true);
      File('${root.path}/wsPng/alix.toml').writeAsStringSync('title = "WsPng"\n');
      Directory('${root.path}/wsPng/assets').createSync();
      File('${root.path}/wsPng/assets/icon.png').writeAsBytesSync(_pngIcon);
      writeTestDeck('${root.path}/wsPng/decks/m.md', '## q\na\n');

      Directory('${root.path}/wsNone/decks').createSync(recursive: true);
      File('${root.path}/wsNone/alix.toml')
          .writeAsStringSync('title = "WsNone"\n');
      writeTestDeck('${root.path}/wsNone/decks/m.md', '## q\na\n');

      writeTestDeck('${root.path}/loose.md', '---\ntitle: Loose\n---\n## q\na\n');
      return root;
    }

    Finder rowOf(String title) =>
        find.ancestor(of: find.text(title), matching: find.byType(InkWell));

    testWidgets('an svg icon renders a tinted SvgPicture', (tester) async {
      final root = iconRoot();
      await tester
          .pumpWidget(MaterialApp(home: PickerScreen(root: root.path)));
      await settlePicker(tester);

      expect(
          find.descendant(
              of: rowOf('WsSvg'), matching: find.byType(SvgPicture)),
          findsOneWidget);
    });

    testWidgets('a raster icon renders an Image.file', (tester) async {
      final root = iconRoot();
      await tester
          .pumpWidget(MaterialApp(home: PickerScreen(root: root.path)));
      await settlePicker(tester);

      expect(
          find.descendant(of: rowOf('WsPng'), matching: find.byType(Image)),
          findsOneWidget);
    });

    testWidgets('a workspace with no icon renders none', (tester) async {
      final root = iconRoot();
      await tester
          .pumpWidget(MaterialApp(home: PickerScreen(root: root.path)));
      await settlePicker(tester);

      final row = rowOf('WsNone');
      expect(find.descendant(of: row, matching: find.byType(SvgPicture)),
          findsNothing);
      expect(
          find.descendant(of: row, matching: find.byType(Image)), findsNothing);
    });

    testWidgets('a deck row never renders an icon', (tester) async {
      final root = iconRoot();
      await tester
          .pumpWidget(MaterialApp(home: PickerScreen(root: root.path)));
      await settlePicker(tester);

      final row = rowOf('Loose');
      expect(find.descendant(of: row, matching: find.byType(SvgPicture)),
          findsNothing);
      expect(
          find.descendant(of: row, matching: find.byType(Image)), findsNothing);
    });
  });

  group('item 12: exam-due badge', () {
    /// Graduates a single-card sourced member deck to real FSRS Review state
    /// (never a hand-constructed `FsrsState`): two full Pass grades, each
    /// re-opened past the previous due date, graduate New -> Learning ->
    /// Review (`fsrs_two_goods_graduate_to_review`, src/scheduler.rs). The
    /// FSRS learning step is a hardcoded 10 minutes (rs-fsrs, no test
    /// knob), so the timestamps are anchored to real "now" (PickerScreen's
    /// own listing always reads real wall-clock time, unlike the direct
    /// bridge calls here, which take an explicit nowMs) rather than a fixed
    /// epoch, so the graduated card reads not-due (its next interval lands
    /// days out) instead of overdue-since-1970.
    Directory examDueRoot() {
      final root = tempRoot('alix-picker-examdue-');
      Directory('${root.path}/ws/decks').createSync(recursive: true);
      File('${root.path}/ws/alix.toml').writeAsStringSync('');
      final deck = '${root.path}/ws/decks/base.md';
      writeTestDeck(deck, '---\ntitle: Base\n---\n## q?\na\n');
      writeTestSources(deck);
      final t0 = DateTime.now().millisecondsSinceEpoch - 902000;
      ReviewSession.open(deckPath: deck, rootDir: root.path, nowMs: BigInt.from(t0))
          .introduce(nowMs: BigInt.from(t0));
      ReviewSession.open(
              deckPath: deck, rootDir: root.path, nowMs: BigInt.from(t0 + 301000))
          .grade(grade: Grade.pass, nowMs: BigInt.from(t0 + 301000));
      ReviewSession.open(
              deckPath: deck, rootDir: root.path, nowMs: BigInt.from(t0 + 902000))
          .grade(grade: Grade.pass, nowMs: BigInt.from(t0 + 902000));
      return root;
    }

    testWidgets('an exam-due deck shows the exam marker, not the due dot',
        (tester) async {
      final root = examDueRoot();
      await tester.pumpWidget(MaterialApp(
        theme: alixDark(),
        home: PickerScreen(root: root.path, dir: '${root.path}/ws'),
      ));
      await settlePicker(tester);

      final row =
          find.ancestor(of: find.text('Base'), matching: find.byType(InkWell));
      expect(find.descendant(of: row, matching: find.text('exam')),
          findsOneWidget);
      expect(find.descendant(of: row, matching: find.byIcon(Icons.circle)),
          findsNothing);
    });

    testWidgets('a plain due deck carries no marker at all',
        (tester) async {
      final root = tempRoot('alix-picker-due-');
      // The picker's listing is read-only and never stamps, so the card
      // needs an explicit id to count as due.
      writeTestDeck(
        '${root.path}/plain.md',
        '---\ntitle: Plain\n---\n## q\na\n<!-- id: card-q1 -->\n',
      );

      await tester.pumpWidget(MaterialApp(
        theme: alixDark(),
        home: PickerScreen(root: root.path),
      ));
      await settlePicker(tester);

      final row = find.ancestor(
          of: find.text('Plain'), matching: find.byType(InkWell));
      expect(find.descendant(of: row, matching: find.byIcon(Icons.circle)),
          findsNothing);
      expect(find.descendant(of: row, matching: find.text('exam')),
          findsNothing);
    });
  });

  group('item 13: mastered rows', () {
    /// Two active decks plus one already mastered. There is no frb setter
    /// for mastered progress (it is normally earned by passing the AI
    /// exam); the store is a plain, unversioned JSON file
    /// (`src/store.rs` `StoreFile`), so the fixture writes it directly,
    /// keyed by the deck's subject (its file name) -- `DeckSummary.mastered`
    /// (src/listing.rs `deck_summary`) reads `Store::deck_mastered` alone,
    /// with no dependency on the deck's actual review state.
    Directory mixedRoot() {
      final root = tempRoot('alix-picker-mastered-');
      File('${root.path}/a-active.md').writeAsStringSync(
        '---\nformat-version: 1\nid: "deck-activea"\ntitle: Active A\n---\n'
        '## q\na\n<!-- id: card-activeaq -->\n',
      );
      File('${root.path}/b-active.md').writeAsStringSync(
        '---\nformat-version: 1\nid: "deck-activeb"\ntitle: Active B\n---\n'
        '## q\na\n<!-- id: card-activebq -->\n',
      );
      File('${root.path}/z-mastered.md').writeAsStringSync(
        '---\nformat-version: 1\nid: "deck-masteredz"\ntitle: Mastered Z\n---\n'
        '## q\na\n<!-- id: card-masteredzq -->\n',
      );
      Directory('${root.path}/.alix/progress').createSync(recursive: true);
      File('${root.path}/.alix/progress/deck-masteredz.json').writeAsStringSync(
        jsonEncode({
          'version': 1,
          'deck_id': 'deck-masteredz',
          'subject': 'z-mastered.md',
          'revision': 1,
          'cards': {},
          'deck': {
            'passed_at_ms': 1,
            'mastered_at_ms': 1,
            'exam_stamp': {'sourced': 'x', 'unsourced_cards': <String>[]},
          },
        }),
      );
      return root;
    }

    testWidgets(
        'a mastered deck is an ordinary row on the main list, with no '
        'Mastered affordance, and stays openable', (tester) async {
      final root = mixedRoot();
      await tester.pumpWidget(MaterialApp(
        theme: alixDark(),
        home: PickerScreen(root: root.path),
      ));
      await settlePicker(tester);

      expect(find.text('Active A'), findsOneWidget);
      expect(find.text('Active B'), findsOneWidget);
      expect(find.text('Mastered Z'), findsOneWidget);
      expect(
        find.byWidgetPredicate(
          (w) => w is PickerDeckRow && w.entry.title == 'Mastered Z',
        ),
        findsOneWidget,
      );
      expect(find.textContaining('Mastered ·'), findsNothing);
      expect(find.text('MASTERED 🎉'), findsNothing);

      // Still openable, to re-review or cram.
      await tester.tap(find.text('Mastered Z'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Recall'));
      await tester.pumpAndSettle();
      expect(find.byType(ReviewScreen), findsOneWidget);
    });

    testWidgets('no mastered decks means no affordance', (tester) async {
      final root = tempRoot('alix-picker-no-mastered-');
      writeTestDeck('${root.path}/a.md', '---\ntitle: A\n---\n## q\na\n');

      await tester.pumpWidget(MaterialApp(
        theme: alixDark(),
        home: PickerScreen(root: root.path),
      ));
      await settlePicker(tester);

      expect(find.text('A'), findsOneWidget);
      expect(find.textContaining('Mastered'), findsNothing);
    });
  });

  group('item 14: workspace dependency tree', () {
    /// A requires-chain nested two deep (base -> mid -> tip) plus a loose
    /// sibling, mirroring `list_members_orders_and_indents_a_requires_chain_
    /// like_the_dependency_forest` (src/listing.rs). `base` is sourced (has
    /// an exam) so `mid`/`tip` stay locked behind it until it is mastered --
    /// a source-less chain never gates (`deck::is_locked`), so this is the
    /// smallest fixture that also exercises the locked-dim rendering.
    Directory requiresChainRoot() {
      final root = tempRoot('alix-picker-tree-');
      final ws = Directory('${root.path}/ws')..createSync();
      final decks = Directory('${ws.path}/decks')..createSync();
      File('${ws.path}/alix.toml').writeAsStringSync('');
      writeTestDeck('${decks.path}/base.md', '---\ntitle: Base\n---\n## q?\na\n');
      writeTestSources('${decks.path}/base.md');
      writeTestDeck(
        '${decks.path}/mid.md',
        '---\nrequires: base\ntitle: Mid\n---\n## q?\na\n',
      );
      writeTestDeck(
        '${decks.path}/tip.md',
        '---\nrequires: mid\ntitle: Tip\n---\n## q?\na\n',
      );
      writeTestDeck('${decks.path}/other.md', '---\ntitle: Other\n---\n## q?\na\n');
      return root;
    }

    testWidgets(
        'member rows render forest order with tree prefixes, and a locked '
        'member is dimmed but still tappable', (tester) async {
      final root = requiresChainRoot();
      await tester.pumpWidget(MaterialApp(
        theme: alixDark(),
        home: PickerScreen(root: root.path, dir: '${root.path}/ws'),
      ));
      await settlePicker(tester);

      expect(find.text('Base'), findsOneWidget);
      expect(find.text('Mid'), findsOneWidget);
      expect(find.text('Tip'), findsOneWidget);
      expect(find.text('Other'), findsOneWidget);

      // Mid's own branch line, and Tip's one level deeper (its ancestor's
      // three-space pad plus its own connector): the lean listing's
      // `entry.tree`, drawn as connected guides per `dependency_forest`.
      final guides = tester
          .widgetList<TreeGuides>(find.byType(TreeGuides))
          .map((g) => g.tree)
          .toList();
      expect(guides, containsAll(['└─ ', '   └─ ']));

      // Base and Other are roots: no tree guides in their row.
      final baseRow =
          find.ancestor(of: find.text('Base'), matching: find.byType(InkWell));
      final otherRow = find.ancestor(
          of: find.text('Other'), matching: find.byType(InkWell));
      expect(find.descendant(of: baseRow, matching: find.byType(TreeGuides)),
          findsNothing);
      expect(find.descendant(of: otherRow, matching: find.byType(TreeGuides)),
          findsNothing);

      // Mid and Tip are locked behind the unmastered sourced Base: dimmed,
      // Base itself is not.
      expect(
          tester
              .widget<Opacity>(
                  find.ancestor(of: find.text('Mid'), matching: find.byType(Opacity)))
              .opacity,
          0.5);
      expect(
          tester
              .widget<Opacity>(
                  find.ancestor(of: find.text('Tip'), matching: find.byType(Opacity)))
              .opacity,
          0.5);
      expect(
          tester
              .widget<Opacity>(
                  find.ancestor(of: find.text('Base'), matching: find.byType(Opacity)))
              .opacity,
          1.0);

      // A locked member is still tappable: browse is allowed, the core
      // enforces the lock at session start, not the picker.
      await tester.tap(find.text('Mid'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Recall'));
      await tester.pumpAndSettle();
      expect(find.byType(ReviewScreen), findsOneWidget);
    });

    testWidgets('the root list (not drilled) shows no tree prefixes',
        (tester) async {
      final root = requiresChainRoot();
      await tester.pumpWidget(MaterialApp(
        theme: alixDark(),
        home: PickerScreen(root: root.path),
      ));
      await settlePicker(tester);

      expect(find.text('ws'), findsOneWidget);
      expect(find.byType(TreeGuides), findsNothing);
      expect(find.text('   └─ '), findsNothing);
    });

    testWidgets(
        'a long member title at a deep indent truncates instead of wrapping',
        (tester) async {
      final root = tempRoot('alix-picker-tree-truncate-');
      final ws = Directory('${root.path}/ws')..createSync();
      final decks = Directory('${ws.path}/decks')..createSync();
      File('${ws.path}/alix.toml').writeAsStringSync('');
      writeTestDeck('${decks.path}/base.md', '---\ntitle: Base\n---\n## q?\na\n');
      writeTestDeck(
        '${decks.path}/mid.md',
        '---\nrequires: base\ntitle: Mid\n---\n## q?\na\n',
      );
      const longTitle = 'A very long member deck title that would wrap onto '
          'more than one line if the row were not truncating it with an '
          'ellipsis instead';
      writeTestDeck(
        '${decks.path}/deep.md',
        '---\nrequires: mid\ntitle: $longTitle\n---\n## q?\na\n',
      );

      await tester.pumpWidget(MaterialApp(
        theme: alixDark(),
        home: PickerScreen(root: root.path, dir: ws.path),
      ));
      await settlePicker(tester);

      // No RenderFlex overflow at the deepest indent (two levels).
      expect(tester.takeException(), isNull);

      final titleWidget = tester.widget<Text>(find.text(longTitle));
      expect(titleWidget.maxLines, 1);
      expect(titleWidget.overflow, TextOverflow.ellipsis);

      final row = find.ancestor(
          of: find.text(longTitle), matching: find.byType(InkWell));
      // The row's fixed minHeight (54, see `_deckRow`); unaffected by indent.
      expect(tester.getSize(row).height, lessThan(70));
    });
  });

  testWidgets('a progress-error row does not open a review', (tester) async {
    final root = tempRoot('alix-picker-progress-error-');
    File('${root.path}/damaged.md').writeAsStringSync(
      '---\nformat-version: 1\nid: "deck-00000000000000000000000000"\ntitle: Damaged\n---\n'
      '## q\na\n<!-- id: card-11111111111111111111111111 -->\n',
    );
    Directory('${root.path}/.alix/progress').createSync(recursive: true);
    File('${root.path}/.alix/progress/deck-00000000000000000000000000.json')
        .writeAsStringSync('{ corrupt');

    await tester.pumpWidget(MaterialApp(
      theme: alixDark(),
      home: PickerScreen(root: root.path),
    ));
    await settlePicker(tester);

    expect(find.text('error'), findsOneWidget);
    await tester.tap(find.text('Damaged'));
    await tester.pumpAndSettle();

    expect(
      find.byType(ReviewScreen),
      findsNothing,
      reason: 'the red row is a diagnostic state, not a dead review action',
    );
  });

  testWidgets('a deck whose held exam was worked on last says so, and '
      'Continue opens the exam', (tester) async {
    final root = Directory.systemTemp.createTempSync('alix-picker-held-');
    addTearDown(() => root.deleteSync(recursive: true));
    final deck = File('${root.path}/rust.md')
      ..writeAsStringSync(
        '---\nformat-version: 1\nid: deck-rust\n---\n## q\na\n'
        '<!-- id: card-q -->\n',
      );
    final start = exam_bridge.examSittingStart(
      deckPath: deck.path,
      rootDir: root.path,
      needsWorkOnly: false,
      nowMs: BigInt.from(1000),
    );
    exam_bridge.heldExamReceive(
      rootDir: root.path,
      carriedJson: File(
        '../../tests/contracts/CarriedReplyDto.json',
      ).readAsStringSync(),
      start: start,
    );

    await tester.pumpWidget(
      MaterialApp(theme: alixDark(), home: PickerScreen(root: root.path)),
    );
    await settlePicker(tester);

    final continueItem = find.byKey(const Key('bar-continue'));
    expect(
      [
        find.textContaining('exam in progress (').evaluate().length,
        find.textContaining('last review (').evaluate().length,
        tester.widget<InkWell>(continueItem).onTap != null,
      ],
      [1, 0, true],
      reason: 'the row names the exam, and Continue is live with no review',
    );

    await tester.tap(continueItem);
    await settlePicker(
      tester,
      until: () => find.byType(ExamScreen).evaluate().isNotEmpty,
    );
    expect(
      [
        find.byType(ExamScreen).evaluate().length,
        find.byType(PickerDepthSheet).evaluate().length,
      ],
      [1, 0],
      reason: 'Continue opens the held exam, not the launch sheet',
    );
  });
}
