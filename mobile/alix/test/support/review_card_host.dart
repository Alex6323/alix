import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';

const _shot = ValueKey('shot');

InlineRunModel run(String text, {bool code = false}) =>
    InlineRunModel(text: text, bold: false, italic: false, code: code);

ReviewSentenceModel sentence(List<InlineRunModel> runs) => ReviewSentenceModel(
  text: runs.map((run) => run.text).join(),
  runs: runs,
);

ReviewStateModel reviewState(
  ReviewCardModel card, {
  ReviewMode mode = ReviewMode.flip,
  ReviewDepth depth = ReviewDepth.recall,
  List<String>? choices,
}) => ReviewStateModel(
  card: card,
  mode: mode,
  depth: depth,
  introducing: false,
  choices: choices,
  choicesMultiple: choices == null ? null : false,
  finished: false,
  remaining: 1,
  reviews: 0,
  passed: 0,
  failed: 0,
  introduced: 0,
  partial: 0,
  canRestart: false,
  dueLeft: 1,
  newLeft: 0,
);

/// A phone-sized screen holding one card, inside the boundary [renderShot]
/// captures.
Widget reviewCardHost(
  ReviewStateModel state, {
  required TextEditingController attempt,
  bool revealed = false,
  int revealedLines = 0,
  ReviewChoiceFeedbackModel? choice,
  ReviewCheckFeedbackModel? checkFeedback,
  bool hintOpened = false,
  int served = 0,
  ValueChanged<int>? onChoose,
  ValueChanged<ReviewGrade>? onGrade,
  ValueChanged<ReviewCardModel>? onHide,
}) {
  return RepaintBoundary(
    key: _shot,
    child: MaterialApp(
      debugShowCheckedModeBanner: false,
      theme: alixDark(),
      home: Scaffold(
        body: ReviewCardView(
          state: state,
          served: served,
          revealed: revealed,
          revealedLines: revealedLines,
          choice: choice,
          multiChoice: null,
          multiSelected: const {},
          checkFeedback: checkFeedback,
          typelineChecked: const [],
          tickedKeypoints: const {},
          sketch: Sketch(),
          onSketchBegin: (_, _) {},
          onSketchExtend: (_) {},
          onSketchEnd: () {},
          onSketchTool: (_) {},
          onSketchUndo: () {},
          onSketchClear: () {},
          attemptOpen: false,
          attemptController: attempt,
          typedControllers: const [],
          serverLive: false,
          tutorCard: null,
          verdictGrade: ReviewGrade.pass,
          onChoose: onChoose ?? (_) {},
          onToggleChoice: (_) {},
          onSubmitChoices: () {},
          onCheck: (_) {},
          onOpenAttempt: () {},
          onToggleKeypoint: (_) {},
          onReveal: () {},
          onRevealNextLine: () {},
          onIntroduce: () {},
          onGrade: onGrade ?? (_) {},
          onOpenTutor: (_) {},
          onOpenTopic: (_) {},
          onHide: onHide,
          hintOpened: hintOpened,
        ),
      ),
    ),
  );
}

void usePhoneScreen(WidgetTester tester) {
  addTearDown(tester.view.reset);
  tester.view.physicalSize = const Size(1080, 2280);
  tester.view.devicePixelRatio = 3.0;
}

/// Writes the host as `<name>.png` into ALIX_RENDER_DIR when that is set.
Future<void> renderShot(WidgetTester tester, String name) async {
  final dir = Platform.environment['ALIX_RENDER_DIR'];
  if (dir == null) return;
  await tester.runAsync(() async {
    final boundary = tester.renderObject<RenderRepaintBoundary>(
      find.byKey(_shot),
    );
    final image = await boundary.toImage(pixelRatio: 3);
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    await File('$dir/$name.png').writeAsBytes(png!.buffer.asUint8List());
  });
}
