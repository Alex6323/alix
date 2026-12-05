import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';

void main() {
  Widget host({required double childHeight}) {
    return MaterialApp(
      home: Scaffold(
        body: SizedBox(
          height: 300,
          child: ScrollWithMoreHint(
            child: SingleChildScrollView(
              primary: true,
              child: SizedBox(height: childHeight, width: 100),
            ),
          ),
        ),
      ),
    );
  }

  double chevronOpacity(WidgetTester tester) {
    final animated = tester.widget<AnimatedOpacity>(
      find.byKey(const ValueKey('more-below')),
    );
    return animated.opacity;
  }

  testWidgets('content that fits shows no chevron', (tester) async {
    await tester.pumpWidget(host(childHeight: 100));
    await tester.pumpAndSettle();
    expect(chevronOpacity(tester), 0,
        reason: 'nothing is hidden, so nothing to announce');
  });

  testWidgets('content below the fold shows the chevron until the bottom',
      (tester) async {
    await tester.pumpWidget(host(childHeight: 900));
    await tester.pumpAndSettle();
    expect(chevronOpacity(tester), 1,
        reason: 'hidden content below must be announced');

    await tester.drag(find.byType(SingleChildScrollView), const Offset(0, -900));
    await tester.pumpAndSettle();
    expect(chevronOpacity(tester), 0,
        reason: 'at the bottom there is nothing more to see');
  });

  testWidgets('content that fits but scrolls sideways shows no chevron',
      (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SizedBox(
            height: 300,
            child: ScrollWithMoreHint(
              child: SingleChildScrollView(
                primary: true,
                child: SingleChildScrollView(
                  key: const ValueKey('wide'),
                  scrollDirection: Axis.horizontal,
                  child: const SizedBox(height: 100, width: 3000),
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(chevronOpacity(tester), 0,
        reason: 'wide content at its left edge is not content below');

    await tester.drag(find.byKey(const ValueKey('wide')), const Offset(-200, 0));
    await tester.pumpAndSettle();
    expect(chevronOpacity(tester), 0,
        reason: 'wide content part way sideways is not content below');
  });

  testWidgets('growing content brings the chevron back, like a reveal',
      (tester) async {
    await tester.pumpWidget(host(childHeight: 100));
    await tester.pumpAndSettle();
    expect(chevronOpacity(tester), 0, reason: 'fits before the growth');

    await tester.pumpWidget(host(childHeight: 900));
    await tester.pumpAndSettle();
    expect(chevronOpacity(tester), 1,
        reason: 'growth past the fold must re-announce');
  });
}
