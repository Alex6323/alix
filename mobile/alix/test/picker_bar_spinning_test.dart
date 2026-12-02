import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/theme.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  Widget bar({required bool spinning, bool reducedMotion = false}) {
    return MaterialApp(
      theme: themeById('dark'),
      home: MediaQuery(
        data: MediaQueryData(disableAnimations: reducedMotion),
        child: Scaffold(
          bottomNavigationBar: PickerBottomBar(
            items: [
              PickerBarItem(
                key: const Key('bar-sync'),
                label: 'Sync',
                icon: Icons.sync,
                spinning: spinning,
                onPressed: spinning ? null : () {},
              ),
            ],
          ),
        ),
      ),
    );
  }

  double turns(WidgetTester tester) => tester
      .widget<RotationTransition>(
        find.descendant(
          of: find.byKey(const Key('bar-sync')),
          matching: find.byType(RotationTransition),
        ),
      )
      .turns
      .value;

  double opacity(WidgetTester tester) => tester
      .widget<Opacity>(
        find.descendant(
          of: find.byKey(const Key('bar-sync')),
          matching: find.byType(Opacity),
        ),
      )
      .opacity;

  testWidgets('a running item turns its glyph at full strength, and an idle '
      'one stands still', (tester) async {
    await tester.pumpWidget(bar(spinning: false));
    final upright = turns(tester);
    await tester.pump(const Duration(milliseconds: 300));
    expect(turns(tester), upright, reason: 'an idle glyph never moves');

    await tester.pumpWidget(bar(spinning: true));
    await tester.pump(const Duration(milliseconds: 300));
    expect(turns(tester), isNot(upright), reason: 'a running glyph turns');
    expect(opacity(tester), 1);

    await tester.pump(const Duration(milliseconds: 1500));
    expect(
      tester.hasRunningAnimations,
      isTrue,
      reason: 'the glyph keeps turning past one full turn',
    );
  });

  testWidgets('a finished item completes its turn and comes to rest upright', (
    tester,
  ) async {
    await tester.pumpWidget(bar(spinning: false));
    final upright = turns(tester);

    await tester.pumpWidget(bar(spinning: true));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pumpWidget(bar(spinning: false));
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      turns(tester),
      isNot(upright),
      reason: 'the turn under way is finished, never cut',
    );

    await tester.pumpAndSettle();
    expect(turns(tester), upright);
    expect(opacity(tester), 1);
  });

  testWidgets('with animations switched off a running item is dimmed and '
      'stands still', (tester) async {
    await tester.pumpWidget(bar(spinning: true, reducedMotion: true));
    final upright = turns(tester);
    await tester.pump(const Duration(milliseconds: 300));
    expect(turns(tester), upright);
    expect(opacity(tester), 0.4);
    expect(tester.hasRunningAnimations, isFalse);
  });
}
