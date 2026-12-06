import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/masked_image.dart';
import 'package:alix_mobile/review/review_models.dart';

import 'support/review_card_host.dart';

const _alt = 'the answer in the alt text';

ReviewRegionModel _region() => ReviewRegionModel(
  role: ReviewRegionRole.asked,
  revealOnAnswer: true,
  x: 1,
  y: 1,
  width: 2,
  height: 2,
  unit: 'px',
);

ReviewCardModel _card({
  List<ReviewImageModel> images = const [],
  List<ReviewImageModel> imagesBack = const [],
  List<ReviewContentUnitModel> frontUnits = const [],
}) => ReviewCardModel(
  front: 'Which arms are these?',
  frontRuns: [run('Which arms are these?')],
  frontUnits: [
    sentence([run('Which arms are these?')]),
    ...frontUnits,
  ],
  back: const ['Bavaria'],
  backRuns: [
    [run('Bavaria')],
  ],
  backUnits: const [],
  answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
  reshaped: false,
  note: const [],
  images: images,
  imagesBack: imagesBack,
);

Future<void> _show(
  WidgetTester tester,
  ReviewCardModel card, {
  bool revealed = false,
}) async {
  usePhoneScreen(tester);
  final attempt = TextEditingController();
  addTearDown(attempt.dispose);
  await tester.pumpWidget(
    reviewCardHost(reviewState(card), attempt: attempt, revealed: revealed),
  );
  for (var i = 0; i < 5; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 20)),
    );
    await tester.pump();
  }
}

void main() {
  final scratch = Directory.systemTemp.createTempSync('picture-missing');
  tearDownAll(() => scratch.deleteSync(recursive: true));
  final gone = '${scratch.path}/gone.png';

  final rows = <String, (ReviewCardModel, bool)>{
    'a plain question picture': (
      _card(images: [ReviewImageModel(src: gone, alt: _alt)]),
      false,
    ),
    'a masked question picture': (
      _card(
        images: [
          ReviewImageModel(src: gone, alt: _alt, regions: [_region()]),
        ],
      ),
      false,
    ),
    'a plain answer picture': (
      _card(imagesBack: [ReviewImageModel(src: gone, alt: _alt)]),
      true,
    ),
    'a plain diagram': (
      _card(
        frontUnits: [
          ReviewDiagramModel(src: gone, width: 120, height: 80, alt: _alt),
        ],
      ),
      false,
    ),
    'a masked diagram': (
      _card(
        frontUnits: [
          ReviewDiagramModel(
            src: gone,
            width: 120,
            height: 80,
            alt: _alt,
            regions: [_region()],
          ),
        ],
      ),
      false,
    ),
  };

  for (final MapEntry(key: name, value: (card, revealed)) in rows.entries) {
    testWidgets('$name whose file is gone says "Picture missing"', (
      tester,
    ) async {
      await _show(tester, card, revealed: revealed);
      expect(
        find.text('Picture missing'),
        findsOneWidget,
        reason: '$name: the missing file must be said, not left blank',
      );
      expect(
        find.text(_alt),
        findsNothing,
        reason: '$name: the alt text can give the answer away',
      );
      final box = tester.getSize(find.byType(PictureMissing));
      expect(
        box.height,
        greaterThanOrEqualTo(48),
        reason: '$name: the notice keeps room, got ${box.height}',
      );
    });
  }

  testWidgets('a picture that loads shows no notice', (tester) async {
    final real = '${scratch.path}/real.png';
    await tester.runAsync(() async {
      final recorder = ui.PictureRecorder();
      ui.Canvas(recorder).drawRect(
        const Rect.fromLTWH(0, 0, 8, 8),
        Paint()..color = const Color(0xFFFFFFFF),
      );
      final image = await recorder.endRecording().toImage(8, 8);
      final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
      File(real).writeAsBytesSync(bytes!.buffer.asUint8List());
    });
    await _show(
      tester,
      _card(
        images: [
          ReviewImageModel(src: real, alt: _alt),
          ReviewImageModel(src: real, alt: _alt, regions: [_region()]),
        ],
      ),
    );
    expect(find.text('Picture missing'), findsNothing);
    expect(find.byType(RawImage), findsOneWidget);
  });
}
