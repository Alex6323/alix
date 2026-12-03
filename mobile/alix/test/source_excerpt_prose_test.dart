import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/shared/source_excerpt.dart';
import 'package:alix_mobile/theme.dart';

const _long =
    'It is possible to declare variable bindings first and initialize them '
    'later, but all variable bindings must be initialized before they are used.';

Widget _host({required bool prose}) {
  final theme = alixDark();
  return MaterialApp(
    theme: theme,
    home: Scaffold(
      body: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: 320,
          child: sourceExcerptBlock(
            theme.extension<AlixTokens>()!,
            path: 'book/declare.md',
            lines: const [(3, _long)],
            truncated: false,
            prose: prose,
          ),
        ),
      ),
    ),
  );
}

void main() {
  final sideways = find.byWidgetPredicate(
    (widget) =>
        widget is SingleChildScrollView &&
        widget.scrollDirection == Axis.horizontal,
  );
  RenderParagraph line(WidgetTester tester) => tester.renderObject(
    find.text(_long, findRichText: true),
  );

  testWidgets('a prose excerpt wraps its long line inside the block and '
      'does not scroll sideways', (tester) async {
    await tester.pumpWidget(_host(prose: false));
    expect(sideways, findsOneWidget,
        reason: 'control: a code excerpt scrolls sideways');
    expect(line(tester).size.width, greaterThan(320),
        reason: 'control: a code line keeps its full width');

    await tester.pumpWidget(_host(prose: true));
    expect(sideways, findsNothing, reason: 'a prose excerpt has no sideways scroll');
    final block = tester.getRect(find.byKey(const ValueKey('source-code')));
    final text = tester.getRect(find.text(_long, findRichText: true));
    expect(text.right, lessThanOrEqualTo(block.right),
        reason: 'the line $text ends inside the block $block');
    expect(text.height, greaterThan(tester.getRect(find.text('3')).height * 1.5),
        reason: 'the long line takes more than one row');
    expect(tester.takeException(), isNull);
  });
}
