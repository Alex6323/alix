import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';

void main() {
  setUpAll(loadAppFonts);

  Widget pairedRoot({required double width, required double textScale}) {
    return MaterialApp(
      theme: alixDark(),
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context).copyWith(
          size: Size(width, 800),
          textScaler: TextScaler.linear(textScale),
        ),
        child: child!,
      ),
      home: PickerView(
        entries: const [],
        deadline: null,
        isRoot: true,
        onOpenEntry: (_) {},
        onAddTutorial: () {},
        onOpenSearch: () {},
        onSync: () {},
        onNew: () {},
        newEnabled: true,
        onOpenLast: (entry, {required paired, hitRoot}) {},
      ),
    );
  }

  for (final width in [360.0, 320.0]) {
    testWidgets(
      'four-item paired bar keeps Continue legible at width $width and scale 2',
      (tester) async {
        tester.view.physicalSize = Size(width, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.resetPhysicalSize);
        addTearDown(tester.view.resetDevicePixelRatio);

        await tester.pumpWidget(pairedRoot(width: width, textScale: 2));

        final paragraph = tester.renderObject<RenderParagraph>(
          find.text('Continue'),
        );
        final slot = tester.getSize(
          find.byKey(const Key('bar-continue')),
        );
        expect(
          paragraph.didExceedMaxLines,
          isFalse,
          reason:
              'the primary action should remain readable: '
              'slot=${slot.width}, intrinsic='
              '${paragraph.getMaxIntrinsicWidth(double.infinity)}',
        );
        expect(
          tester.getRect(find.text('Continue')).width,
          lessThanOrEqualTo(slot.width),
          reason: 'the drawn label stays inside its slot',
        );
      },
    );
  }

  for (final width in [360.0, 320.0]) {
    testWidgets(
      'five labels are drawn whole and at one size at width $width and scale 2',
      (tester) async {
        tester.view.physicalSize = Size(width, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.resetPhysicalSize);
        addTearDown(tester.view.resetDevicePixelRatio);
        await tester.pumpWidget(
          MaterialApp(
            theme: alixDark(),
            builder: (context, child) => MediaQuery(
              data: MediaQuery.of(
                context,
              ).copyWith(textScaler: const TextScaler.linear(2)),
              child: child!,
            ),
            home: PickerView(
              entries: const [],
              deadline: null,
              isRoot: true,
              onOpenEntry: (_) {},
              onAddTutorial: () {},
              onOpenSearch: () {},
              onSwitchDesktop: () {},
              onSync: () {},
              onNew: () {},
              onOpenLast: (entry, {required paired, hitRoot}) {},
            ),
          ),
        );
        final rects = {
          for (final label in ['Search', 'Switch', 'Continue', 'Sync', 'Add'])
            label: tester.getRect(find.text(label)),
        };
        expect(
          {for (final rect in rects.values) rect.height.toStringAsFixed(1)},
          hasLength(1),
          reason: 'one label size: $rects',
        );
        expect(
          rects['Continue']!.width,
          lessThan(width / 5),
          reason: 'Continue fits a fifth of the bar',
        );
        expect(
          tester.getSize(find.text('Continue')).width,
          rects['Continue']!.width,
          reason: 'Continue is not shrunk to fit',
        );
      },
    );
  }

  testWidgets('screen-reader order matches the five-item visual order', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    try {
      await tester.pumpWidget(pairedRoot(width: 360, textScale: 1));

      final labels = <String>[];
      void collect(SemanticsNode node) {
        if (const {'Search', 'Switch', 'Continue', 'Sync', 'Add'}.contains(node.label)) {
          labels.add(node.label);
        }
        node.visitChildren((child) {
          collect(child);
          return true;
        });
      }

      collect(
        tester
            .binding
            .renderViews
            .first
            .owner!
            .semanticsOwner!
            .rootSemanticsNode!,
      );
      expect(labels, ['Search', 'Switch', 'Continue', 'Sync', 'Add']);
    } finally {
      semantics.dispose();
    }
  });
}
