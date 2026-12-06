import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

final topicPage = find.byKey(const ValueKey('topic-page'));

/// Scrolls a shown topic page to its end and taps its Next. False when no
/// topic page is shown.
Future<bool> passTopicPageIfShown(WidgetTester tester) async {
  if (topicPage.evaluate().isEmpty) return false;
  await tester.drag(
    find.descendant(
      of: topicPage,
      matching: find.byKey(const ValueKey('answer-region')),
    ),
    const Offset(0, -20000),
    warnIfMissed: false,
  );
  await tester.pumpAndSettle();
  await tester.tap(
    find.descendant(of: topicPage, matching: find.widgetWithText(InkWell, 'Next')),
  );
  await tester.pumpAndSettle();
  return true;
}
