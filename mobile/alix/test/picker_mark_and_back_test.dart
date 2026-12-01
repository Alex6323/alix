import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/theme.dart';

double _luminance(Color color) {
  double channel(double value) => value <= 0.03928
      ? value / 12.92
      : math.pow((value + 0.055) / 1.055, 2.4).toDouble();
  return 0.2126 * channel(color.r) +
      0.7152 * channel(color.g) +
      0.0722 * channel(color.b);
}

double _contrast(Color a, Color b) {
  final hi = math.max(_luminance(a), _luminance(b));
  final lo = math.min(_luminance(a), _luminance(b));
  return (hi + 0.05) / (lo + 0.05);
}

void main() {
  test('the marked title reads at 4.5 to 1 or better on every theme', () {
    final failing = [
      for (final theme in alixThemes)
        if (_contrast(
              pickerMarkColor(theme.data),
              theme.data.scaffoldBackgroundColor,
            ) <
            4.5)
          '${theme.id}: '
              '${_contrast(pickerMarkColor(theme.data), theme.data.scaffoldBackgroundColor).toStringAsFixed(2)}',
    ];
    expect(failing, isEmpty);
  });

  testWidgets('back closes an open search and leaves the route alone; with '
      'no search open it pops', (tester) async {
    for (final searchOpen in [true, false]) {
      var closed = 0;
      await tester.pumpWidget(
        MaterialApp(
          key: ValueKey(searchOpen),
          theme: alixDark(),
          home: const Scaffold(body: Text('below')),
        ),
      );
      final navigator = tester.state<NavigatorState>(find.byType(Navigator));
      navigator.push(
        MaterialPageRoute<void>(
          builder: (_) => PickerView(
            entries: const [],
            deadline: null,
            isRoot: true,
            onOpenEntry: (_) {},
            onAddTutorial: () {},
            onOpenSearch: () {},
            searchOpen: searchOpen,
            onCloseSearch: () => closed++,
          ),
        ),
      );
      await tester.pumpAndSettle();

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();

      expect(
        [closed, find.byType(PickerView).evaluate().length],
        searchOpen ? [1, 1] : [0, 0],
        reason: 'search open: $searchOpen',
      );
    }
  });

  testWidgets('the server heading scrolls up with the list, then stays under '
      'the top bar while its rows pass beneath it', (tester) async {
    PickerEntry row(String title) => PickerEntry(
      title: title,
      path: '/d/$title',
      isWorkspace: true,
      canSetDeadline: false,
      due: false,
      canRecognize: false,
      isTrace: false,
      mastered: false,
      examDue: false,
      examable: false,
      locked: false,
      progressError: false,
      indent: 0,
      tree: '',
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: PickerView(
          entries: [for (var i = 0; i < 3; i++) row('own $i')],
          deadline: null,
          isRoot: true,
          onOpenEntry: (_) {},
          onAddTutorial: () {},
          pairedLabel: 'srv',
          pairedEntries: [for (var i = 0; i < 30; i++) row('far $i')],
        ),
      ),
    );
    final heading = find.byType(PickerPairedHeading);
    final listTop = tester.getTopLeft(find.byType(CustomScrollView)).dy;
    final before = tester.getTopLeft(heading).dy;

    await tester.drag(find.byType(CustomScrollView), const Offset(0, -900));
    await tester.pump();

    expect(before, greaterThan(listTop + 100), reason: 'starts below own rows');
    expect(heading, findsOneWidget, reason: 'still built after the scroll');
    expect(
      tester.getTopLeft(heading).dy,
      closeTo(listTop + 8, 0.5),
      reason: 'pinned under the top bar',
    );
    expect(
      find.text('far 0').hitTestable(),
      findsNothing,
      reason: 'its first row has scrolled beneath it',
    );
  });

  testWidgets('the list tells accessibility how many items it holds: its own '
      'rows, the server heading and the server rows', (tester) async {
    PickerEntry row(String title) => PickerEntry(
      title: title,
      path: '/d/$title',
      isWorkspace: true,
      canSetDeadline: false,
      due: false,
      canRecognize: false,
      isTrace: false,
      mastered: false,
      examDue: false,
      examable: false,
      locked: false,
      progressError: false,
      indent: 0,
      tree: '',
    );
    final semantics = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        MaterialApp(
          theme: alixDark(),
          home: PickerView(
            entries: [for (var i = 0; i < 10; i++) row('own $i')],
            deadline: null,
            isRoot: true,
            onOpenEntry: (_) {},
            onAddTutorial: () {},
            pairedLabel: 'srv',
            pairedEntries: [for (var i = 0; i < 10; i++) row('far $i')],
            onOpenPairedEntry: (_) {},
          ),
        ),
      );

      SemanticsNode? scrollNode(SemanticsNode node) {
        if (node.getSemanticsData().hasAction(SemanticsAction.scrollToOffset)) {
          return node;
        }
        SemanticsNode? result;
        node.visitChildren((child) {
          result ??= scrollNode(child);
          return result == null;
        });
        return result;
      }

      final root =
          tester.binding.renderViews.first.owner!.semanticsOwner!.rootSemanticsNode!;
      expect(
        scrollNode(root)!.getSemanticsData().scrollChildCount,
        21,
        reason: 'ten own rows, one heading, ten server rows',
      );
    } finally {
      semantics.dispose();
    }
  });
}
