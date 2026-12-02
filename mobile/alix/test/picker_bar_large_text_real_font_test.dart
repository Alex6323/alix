import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';

void main() {
  // Without the app's faces every glyph is a square as wide as the font
  // size, which no phone shows.
  setUpAll(loadAppFonts);

  for (final width in [360.0, 320.0]) {
    testWidgets('paired-root side actions keep 48-pixel taps at width $width', (
      tester,
    ) async {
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
            ).copyWith(textScaler: TextScaler.linear(2)),
            child: child!,
          ),
          home: PickerView(
            entries: const [],
            deadline: null,
            isRoot: true,
            onOpenEntry: (_) {},
            onAddTutorial: () {},
            onOpenSearch: () {},
            onSyncAll: () {},
            onNew: () {},
            newEnabled: true,
            onOpenLast: (entry, {required paired, hitRoot}) {},
          ),
        ),
      );

      expect(
        tester.getCenter(find.byKey(const Key('bar-continue'))).dx,
        width / 2,
      );
      for (final key in ['bar-search', 'bar-sync', 'bar-new']) {
        expect(
          tester.getSize(find.byKey(Key(key))).width,
          greaterThanOrEqualTo(48),
          reason: '$key needs a usable tap width',
        );
      }
    });
  }

  testWidgets(
    'Continue remains visibly legible at width 320 and text scale 2',
    (tester) async {
      tester.view.physicalSize = const Size(320, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      await tester.pumpWidget(
        MaterialApp(
          theme: alixDark(),
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(
              context,
            ).copyWith(textScaler: TextScaler.linear(2)),
            child: child!,
          ),
          home: PickerView(
            entries: const [],
            deadline: null,
            isRoot: true,
            onOpenEntry: (_) {},
            onAddTutorial: () {},
            onOpenSearch: () {},
            onOpenLast: (entry, {required paired, hitRoot}) {},
          ),
        ),
      );

      final paragraph = tester.renderObject<RenderParagraph>(
        find.text('Continue'),
      );
      expect(paragraph.didExceedMaxLines, isFalse);
    },
  );
}
