import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';

import 'package:alix_mobile/picker/picker_widgets.dart' show PickerBottomBar;
import 'package:alix_mobile/review/blank_words.dart';
import 'package:alix_mobile/review/masked_image.dart';
import 'package:alix_mobile/review/review_bottom_bar.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/review/sketch_canvas.dart';
import 'package:alix_mobile/review/unit_widgets.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/shared/inline_runs.dart';
import 'package:alix_mobile/shared/source_excerpt.dart';
import 'package:alix_mobile/theme.dart';

const _sans = 'IBM Plex Sans';

// One measure for the whole card, so the question and the answer wrap on
// the same column instead of each finding its own.
const _cardMeasure = 560.0;
const _noteInset = 18.0;

/// A note is prose dimmer than the answer, marked by a hairline in its badge's
/// colour with the badge word above the text: no box, no wash, nothing that
/// competes with the answer for attention.
class NoteBlock extends StatelessWidget {
  const NoteBlock({super.key, required this.badge, required this.children});

  final ReviewBadge badge;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final accent = badgeColour(badge, Theme.of(context).brightness);
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.fromLTRB(_noteInset - 1, 2, 0, 2),
      decoration: BoxDecoration(
        border: Border(left: BorderSide(color: accent, width: 1)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            badge.name.toUpperCase(),
            style: TextStyle(
              fontFamily: monoFontFamily,
              fontSize: 10.5,
              height: 1.5,
              letterSpacing: 1.7,
              fontWeight: FontWeight.w600,
              color: accent,
            ),
          ),
          const SizedBox(height: 6),
          ...children,
        ],
      ),
    );
  }
}

/// GitHub's badge colours, the light set on a light theme and the dark set on
/// a dark one, the same on every palette.
Color badgeColour(ReviewBadge badge, Brightness brightness) {
  final light = brightness == Brightness.light;
  return switch (badge) {
    ReviewBadge.note => light
        ? const Color(0xFF0969DA)
        : const Color(0xFF4493F8),
    ReviewBadge.tip => light ? const Color(0xFF1A7F37) : const Color(0xFF3FB950),
    ReviewBadge.important => light
        ? const Color(0xFF8250DF)
        : const Color(0xFFAB7DF8),
    ReviewBadge.warning => light
        ? const Color(0xFF9A6700)
        : const Color(0xFFD29922),
    ReviewBadge.caution => light
        ? const Color(0xFFCF222E)
        : const Color(0xFFF85149),
  };
}

class ReviewCardView extends StatelessWidget {
  const ReviewCardView({
    super.key,
    required this.state,
    this.served = 0,
    required this.revealed,
    required this.revealedLines,
    required this.choice,
    required this.multiChoice,
    required this.multiSelected,
    required this.checkFeedback,
    required this.typelineChecked,
    required this.tickedKeypoints,
    required this.sketch,
    required this.onSketchBegin,
    required this.onSketchExtend,
    required this.onSketchEnd,
    required this.onSketchTool,
    required this.onSketchUndo,
    required this.onSketchClear,
    required this.attemptOpen,
    required this.attemptController,
    required this.typedControllers,
    required this.serverLive,
    required this.tutorCard,
    required this.verdictGrade,
    required this.onChoose,
    required this.onToggleChoice,
    required this.onSubmitChoices,
    required this.onCheck,
    required this.onOpenAttempt,
    required this.onToggleKeypoint,
    required this.onReveal,
    required this.onRevealNextLine,
    required this.onIntroduce,
    required this.onGrade,
    required this.onOpenTutor,
    required this.onOpenTopic,
    this.onOpenHint,
    this.onOpenTopicAnswered,
    this.onSkip,
    this.onOpenSource,
    this.onHide,
    this.onOpenNotes,
    this.barOffers,
    this.answerKey,
    this.keyboardOpen = false,
    this.hintOpened = false,
    this.onTopicRead,
  });

  final ReviewStateModel state;

  /// A change starts both regions of the card at the top.
  final int served;
  final bool revealed;
  final int revealedLines;
  final ReviewChoiceFeedbackModel? choice;
  final ReviewMultiChoiceFeedbackModel? multiChoice;
  final Set<int> multiSelected;
  final ReviewCheckFeedbackModel? checkFeedback;

  /// TypeLine's accepted prefix, rendered above the one current field.
  final List<ReviewTypedResultModel> typelineChecked;
  final Set<int> tickedKeypoints;
  final Sketch sketch;
  final void Function(Offset point, PointerDeviceKind kind) onSketchBegin;
  final ValueChanged<Offset> onSketchExtend;
  final VoidCallback onSketchEnd;
  final ValueChanged<SketchTool> onSketchTool;
  final VoidCallback onSketchUndo;
  final VoidCallback onSketchClear;
  final bool attemptOpen;
  final TextEditingController attemptController;
  final List<TextEditingController> typedControllers;
  final bool serverLive;
  final ReviewTutorCardModel? tutorCard;
  final ReviewGrade verdictGrade;
  final ValueChanged<int> onChoose;
  final ValueChanged<int> onToggleChoice;
  final VoidCallback onSubmitChoices;
  final ValueChanged<List<String>> onCheck;
  final VoidCallback onOpenAttempt;
  final ValueChanged<int> onToggleKeypoint;
  final VoidCallback onReveal;
  final VoidCallback onRevealNextLine;
  final VoidCallback onIntroduce;
  final ValueChanged<ReviewGrade> onGrade;
  final ValueChanged<ReviewTutorCardModel> onOpenTutor;
  final ValueChanged<ReviewCardModel> onOpenTopic;
  final ValueChanged<ReviewCardModel>? onOpenHint;

  /// Context opened from the bar once the card is answered, where the sheet
  /// must not offer hints; without it [onOpenTopic] is called.
  final ValueChanged<ReviewCardModel>? onOpenTopicAnswered;

  /// Null dims Skip: there is nowhere to move the card.
  final VoidCallback? onSkip;
  final ValueChanged<ReviewCardModel>? onOpenSource;
  final ValueChanged<ReviewCardModel>? onHide;
  final ValueChanged<ReviewCardModel>? onOpenNotes;
  final ReviewBarOffers? barOffers;

  /// Marks the answer region, so a sheet can start at its top edge.
  final GlobalKey? answerKey;
  final bool keyboardOpen;

  /// A hint was opened on this card, so a top grade is stored as the middle
  /// one and is switched off.
  final bool hintOpened;

  /// Non-null while the card's topic is still to be read: the topic's page
  /// stands in the card's place, and its Next calls this.
  final VoidCallback? onTopicRead;

  bool get _hasChoices => state.choices?.isNotEmpty ?? false;
  bool get _isMulti => state.choicesMultiple == true;
  bool get _isTyping =>
      state.mode == ReviewMode.typing || state.mode == ReviewMode.typeLine;
  bool get _isExplain =>
      state.mode == ReviewMode.explain &&
      !state.introducing &&
      state.keypoints != null;

  int? _askedHolesInRuns(Iterable<InlineRunModel> runs) {
    var count = 0;
    for (final run in runs) {
      final holes = '⍰'.allMatches(run.text).length;
      if (holes > 0 && run.math != null) return null;
      count += holes;
    }
    return count;
  }

  int? _askedHolesInUnits(Iterable<ReviewContentUnitModel> units) {
    var count = 0;
    for (final unit in units) {
      int? nested;
      switch (unit) {
        case ReviewSentenceModel(:final runs):
          nested = _askedHolesInRuns(runs);
        case ReviewCodeModel(:final lines):
          if (lines.any((line) => line.contains('⍰'))) return null;
          nested = 0;
        case ReviewDiagramModel():
          nested = 0;
        case ReviewChecklistModel(:final items):
          nested = _askedHolesInRuns(items.expand((item) => item.runs));
        case ReviewTableModel(:final header, :final rows):
          nested = _askedHolesInRuns([
            ...header.expand((cell) => cell),
            ...rows.expand((row) => row).expand((cell) => cell),
          ]);
        case ReviewQuoteModel(:final units):
          nested = _askedHolesInUnits(units);
      }
      if (nested == null) return null;
      count += nested;
    }
    return count;
  }

  bool _blanksAreInputs(ReviewCardModel card) {
    if (state.mode != ReviewMode.typing ||
        state.introducing ||
        card.holeSteps.isEmpty) {
      return false;
    }
    final holes = card.frontUnits == null
        ? _askedHolesInRuns(card.frontRuns)
        : _askedHolesInUnits(card.frontUnits!);
    if (holes != card.holeSteps.length ||
        card.holeSteps.any(
          (step) => step < 0 || step >= typedControllers.length,
        )) {
      return false;
    }
    final results = checkFeedback?.results;
    return results == null ||
        card.holeSteps.every((step) => step < results.length);
  }

  bool _lineDone(ReviewCardModel card) {
    return state.mode == ReviewMode.lineByLine &&
        revealedLines >= revealStepCount(card);
  }

  @override
  Widget build(BuildContext context) =>
      _CardPicks(served: served, child: _card(context));

  Widget _card(BuildContext context) {
    final card = state.card!;
    final tokens = Theme.of(context).alix;
    final answered = _answered(card);
    if (onTopicRead case final onRead?) {
      return _topicPage(context, card, tokens, onRead);
    }
    if (card.frontSteps.isEmpty) {
      return _layout(
        context,
        card,
        answered,
        body: _plainBody(context, card, tokens, answered: answered),
        onHide: () => onHide?.call(card),
      );
    }
    return _BlanksHide(
      served: served,
      answered: answered,
      builder: (context, hidden, toggle) => _layout(
        context,
        card,
        answered,
        body: _clozeBody(
          context,
          card,
          tokens,
          answered: answered,
          blanksHidden: hidden,
          onShowBlanks: toggle,
        ),
        onHide: toggle,
      ),
    );
  }

  Widget _layout(
    BuildContext context,
    ReviewCardModel card,
    bool answered, {
    required Widget body,
    required VoidCallback onHide,
  }) {
    return Column(
      children: [
        Expanded(child: body),
        Builder(
          builder: (context) =>
              _legend(context, card, _PicksScope.of(context)),
        ),
        if (!keyboardOpen)
          Builder(
            builder: (context) {
              final picks = _PicksScope.of(context);
              return _gradesInBar(card, picks)
                  ? _gradeBar(context, picks)
                  : _bar(card, answered, onHide);
            },
          ),
      ],
    );
  }

  Widget _plainBody(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens, {
    required bool answered,
  }) {
    return _CardBody(
      questionFirst: _hasChoices && !answered,
      question: _region(
        key: const ValueKey('question-region'),
        contentKey: const ValueKey('question-content'),
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 20),
        child: Opacity(
          opacity: answered ? _answeredQuestionOpacity : 1,
          child: _head(context, card, tokens, answered: answered),
        ),
      ),
      divider: _measured(_divider(tokens), heightFactor: 1),
      answer: _answerAnchor(
        Stack(
          fit: StackFit.expand,
          children: [
            _region(
              key: const ValueKey('answer-region'),
              contentKey: const ValueKey('answer-content'),
              padding: const EdgeInsets.fromLTRB(20, 16, 20, 8),
              child: _answer(context, card, tokens, answered: answered),
            ),
            if (_awaitsFreeRecall)
              Positioned.fill(child: _recallCue(tokens)),
          ],
        ),
      ),
    );
  }

  Widget _topicPage(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens,
    VoidCallback onRead,
  ) {
    final theme = Theme.of(context);
    final heading = card.topicRuns.isEmpty ? null : card.topicRuns.first;
    return _TopicPage(
      key: ValueKey('topic-page:${card.topic.join('\n')}'),
      onRead: onRead,
      question: _region(
        key: const ValueKey('question-region'),
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 20),
        child: runsOrText(
          heading,
          card.topicTitle,
          style: _questionStyle(context),
          textAlign: TextAlign.center,
        ),
      ),
      divider: _measured(_divider(tokens), heightFactor: 1),
      answer: _region(
        key: const ValueKey('answer-region'),
        padding: const EdgeInsets.fromLTRB(20, 16, 20, 8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: _topicProse(
            card,
            tokens,
            _topicProseStyle(theme, tokens),
          ).skip(1).toList(),
        ),
      ),
    );
  }

  bool get _awaitsFreeRecall =>
      !state.introducing &&
      !_hasChoices &&
      !_isDrawing &&
      switch (state.mode) {
        ReviewMode.flip => !revealed,
        ReviewMode.lineByLine => revealedLines == 0,
        _ => false,
      };

  Widget _recallCue(AlixTokens tokens) {
    return IgnorePointer(
      child: LayoutBuilder(
        builder: (context, box) {
          if (box.maxHeight < _recallCueSize + 2 * _recallCueMargin) {
            return const SizedBox.shrink();
          }
          return Center(
            child: Icon(
              Icons.record_voice_over_outlined,
              key: const ValueKey('answer-recall-cue'),
              size: _recallCueSize,
              color: tokens.dim.withValues(alpha: 0.45),
              semanticLabel: 'Say the answer, then reveal it',
            ),
          );
        },
      ),
    );
  }

  Widget _clozeBody(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens, {
    required bool answered,
    required bool blanksHidden,
    required VoidCallback onShowBlanks,
  }) {
    return LayoutBuilder(
      builder: (context, box) {
        return GestureDetector(
          key: const ValueKey('card-body'),
          behavior: HitTestBehavior.opaque,
          onTap: blanksHidden ? onShowBlanks : null,
          child: SizedBox(
            height: box.maxHeight,
            child: ScrollWithMoreHint(
              child: SingleChildScrollView(
                primary: true,
                child: ConstrainedBox(
                  constraints: BoxConstraints(minHeight: box.maxHeight),
                  child: Align(
                    alignment: Alignment.topCenter,
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        _groupRegion(
                          key: const ValueKey('question-region'),
                          padding: const EdgeInsets.fromLTRB(20, 8, 20, 14),
                          child: _head(
                            context,
                            card,
                            tokens,
                            answered: answered && !blanksHidden,
                            blanksHidden: blanksHidden,
                          ),
                        ),
                        _answerAnchor(
                          _groupRegion(
                            key: const ValueKey('answer-region'),
                            contentKey: const ValueKey('answer-content'),
                            padding: const EdgeInsets.fromLTRB(20, 8, 20, 8),
                            child: blanksHidden
                                ? const SizedBox.shrink()
                                : _answer(
                                    context,
                                    card,
                                    tokens,
                                    answered: answered,
                                  ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
        );
      },
    );
  }

  bool _answered(ReviewCardModel card) =>
      revealed ||
      checkFeedback != null ||
      choice != null ||
      multiChoice != null ||
      _lineDone(card);

  Widget _answerAnchor(Widget region) {
    final key = answerKey;
    return key == null ? region : KeyedSubtree(key: key, child: region);
  }

  /// One scrolling region of the card, its content on the reading measure.
  Widget _region({
    required Key key,
    Key? contentKey,
    required EdgeInsets padding,
    required Widget child,
  }) {
    return KeyedSubtree(
      key: key,
      child: ScrollWithMoreHint(
        key: ValueKey(served),
        child: SingleChildScrollView(
          primary: true,
          child: _RegionContent(
            child: SizeChangedLayoutNotifier(
              child: _measured(
                Padding(
                  key: contentKey,
                  padding: padding,
                  child: _lineWidth(padding.horizontal, child),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }


  Widget _groupRegion({
    required Key key,
    Key? contentKey,
    required EdgeInsets padding,
    required Widget child,
  }) {
    return KeyedSubtree(
      key: key,
      child: _measured(
        Padding(
          key: contentKey,
          padding: padding,
          child: _lineWidth(padding.horizontal, child),
        ),
      ),
    );
  }

  Widget _measured(Widget child, {double? heightFactor}) {
    return Center(
      heightFactor: heightFactor,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: _cardMeasure),
        child: SizedBox(width: double.infinity, child: child),
      ),
    );
  }

  Widget _head(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens, {
    required bool answered,
    bool blanksHidden = false,
  }) {
    final rectsLifted =
        !blanksHidden &&
        (answered ||
            questionAt(
              card,
              filledFrontSteps(
                card,
                mode: state.mode,
                introducing: state.introducing,
                answered: answered,
                revealedLines: revealedLines,
              ),
            ).rectsRevealed);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        _front(
          context,
          card,
          tokens,
          answered: answered,
          blanksHidden: blanksHidden,
        ),
        for (final image in card.images) ...[
          const SizedBox(height: 12),
          _cardImage(context, image, rectsLifted),
        ],
      ],
    );
  }

  Widget _answer(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens, {
    required bool answered,
  }) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        _body(context, card, tokens),
        if (answered)
          for (final image in card.imagesBack) ...[
            const SizedBox(height: 12),
            _cardImage(context, image, answered),
          ],
      ],
    );
  }

  Widget _cardImage(
    BuildContext context,
    ReviewImageModel image,
    bool answered,
  ) {
    if (image.regions.isEmpty && image.crop == null) {
      return Image.file(
        File(image.src),
        height: 180,
        semanticLabel: image.alt,
        errorBuilder: (_, _, _) => const PictureMissing(height: 180),
      );
    }
    return MaskedCardImage(
      provider: FileImage(File(image.src)),
      image: image,
      answered: answered,
      height: 180,
      onAskedGone: () => ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(
          content: Text(
            'a blank lies outside the image, so its question cannot be drawn',
          ),
        ),
      ),
    );
  }

  Widget _front(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens, {
    required bool answered,
    bool blanksHidden = false,
  }) {
    final style = _questionStyle(context);
    final blanksAreInputs = !blanksHidden && _blanksAreInputs(card);
    final question = blanksAreInputs || blanksHidden
        ? questionAt(card, 0)
        : questionAt(
            card,
            filledFrontSteps(
              card,
              mode: state.mode,
              introducing: state.introducing,
              answered: answered,
              revealedLines: revealedLines,
            ),
          );
    var hole = 0;
    final AskedHoleSpanBuilder? askedHoleSpanBuilder = blanksAreInputs
        ? (runStyle) {
            final readingIndex = hole++;
            final step = card.holeSteps[readingIndex];
            final feedback = checkFeedback;
            if (feedback == null) {
              return _blankFieldSpan(
                context,
                card,
                tokens,
                runStyle,
                readingIndex,
                step,
              );
            }
            return _blankFeedbackSpan(feedback.results[step], tokens, runStyle);
          }
        : null;
    final units = question.frontUnits;
    final words = blankWords(card);
    if (units == null) {
      return runsOrText(
        question.frontRuns,
        question.front,
        style: style,
        contextHoles: true,
        tokens: tokens,
        askedHoleSpanBuilder: askedHoleSpanBuilder,
        wholeCode: true,
        codeFontSize: _questionCodeSize,
        codeFontWeight: FontWeight.w400,
        blankWords: words?.single,
      );
    }
    final textAt = <int>[];
    var texts = 0;
    for (final unit in units) {
      textAt.add(texts);
      texts += questionTexts(const [], [unit])?.length ?? 0;
    }
    return Column(
      crossAxisAlignment: _blockAlignment(units),
      children: [
        for (final (index, unit) in units.indexed) ...[
          if (index > 0) const SizedBox(height: 10),
          switch (unit) {
            ReviewDiagramModel() => diagramWidget(unit, answered: answered),
            ReviewSentenceModel(:final text, :final runs) => runsOrText(
              runs,
              text,
              style: style,
              contextHoles: true,
              tokens: tokens,
              askedHoleSpanBuilder: askedHoleSpanBuilder,
              wholeCode: true,
              codeFontSize: _questionCodeSize,
              codeFontWeight: FontWeight.w400,
              blankWords: words?.elementAtOrNull(textAt[index]),
            ),
            ReviewCodeModel(:final lines) => codeBlock(
              lines,
              tokens.code,
              blankTokens: tokens,
            ),
            _ => unitWidget(
              unit,
              tokens,
              style,
              TextAlign.start,
              askedHoleSpanBuilder: askedHoleSpanBuilder,
            ),
          },
        ],
      ],
    );
  }

  InlineSpan _blankFieldSpan(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens,
    TextStyle style,
    int readingIndex,
    int step,
  ) {
    final em = MediaQuery.textScalerOf(context).scale(style.fontSize ?? 14);
    final last = readingIndex == card.holeSteps.length - 1;
    OutlineInputBorder border(Color color) => OutlineInputBorder(
      borderRadius: BorderRadius.circular(em),
      borderSide: BorderSide(color: color, width: 2),
    );
    return WidgetSpan(
      alignment: PlaceholderAlignment.baseline,
      baseline: TextBaseline.alphabetic,
      child: SizedBox(
        width: em * 5,
        child: TextField(
          key: ValueKey('cloze-field-$readingIndex'),
          controller: typedControllers[step],
          textAlign: TextAlign.center,
          textInputAction: last ? TextInputAction.done : TextInputAction.next,
          onSubmitted: last ? (_) => _submitTyped(card) : null,
          style: style.copyWith(height: 1),
          decoration: InputDecoration(
            isDense: true,
            filled: true,
            fillColor: tokens.boltHi.withValues(alpha: 0.16),
            contentPadding: EdgeInsets.symmetric(
              horizontal: 10,
              vertical: em * 0.15,
            ),
            enabledBorder: border(tokens.boltHi),
            focusedBorder: border(tokens.bolt),
            border: border(tokens.boltHi),
          ),
        ),
      ),
    );
  }

  InlineSpan _blankFeedbackSpan(
    ReviewTypedResultModel result,
    AlixTokens tokens,
    TextStyle style,
  ) {
    if (result.passed) {
      return TextSpan(
        text: result.expected,
        style: style.copyWith(color: tokens.good),
      );
    }
    return TextSpan(
      children: [
        if (result.input.isNotEmpty)
          TextSpan(
            text: result.input,
            style: style.copyWith(
              color: tokens.again,
              decoration: TextDecoration.lineThrough,
            ),
          ),
        if (result.input.isNotEmpty) const TextSpan(text: ' '),
        TextSpan(
          text: result.expected,
          style: style.copyWith(color: tokens.boltHi),
        ),
      ],
    );
  }

  /// Prose shrinks to its widest line and the region centres it; a block
  /// holding anything else spans the measure, as on the web.
  CrossAxisAlignment _blockAlignment(Iterable<ReviewContentUnitModel> units) =>
      units.every((unit) => unit is ReviewSentenceModel)
      ? CrossAxisAlignment.start
      : CrossAxisAlignment.stretch;

  Widget _divider(AlixTokens tokens) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 20),
      child: Container(
        key: const ValueKey('card-divider'),
        height: 1,
        decoration: BoxDecoration(color: tokens.line),
      ),
    );
  }

  bool get _isDrawing => state.input == ReviewInput.draw;

  /// Above `_isTyping`: a draw card would otherwise take the typing branch and
  /// ask for the thing the deck says cannot be typed.
  Widget _sketchBody(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens,
  ) {
    final ink = Theme.of(context).colorScheme.onSurface;
    final canvas = DecoratedBox(
      decoration: BoxDecoration(
        border: Border.all(color: tokens.line),
        borderRadius: BorderRadius.circular(12),
      ),
      child: ClipRRect(
        borderRadius: BorderRadius.circular(12),
        child: SketchCanvas(
          sketch: sketch,
          ink: ink,
          frozen: revealed,
          onBegin: onSketchBegin,
          onExtend: onSketchExtend,
          onEnd: onSketchEnd,
        ),
      ),
    );
    // The answer region scrolls, so it hands down an unbounded height and the
    // canvas must claim a definite one. A share of the viewport rather than a
    // fixed number, so a tablet gets the room it has and a phone stays honest.
    final box = SizedBox(
      height: MediaQuery.sizeOf(context).height * 0.38,
      child: canvas,
    );
    if (revealed && card.frontSteps.isNotEmpty) {
      return box;
    }
    if (revealed) {
      // The attempt stays on screen beside the answer: the sketch is not the
      // answer, it is what the learner grades themselves against.
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          box,
          const SizedBox(height: 12),
          Center(child: _answerUnits(context, card.backUnits, tokens)),
        ],
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [box, const SizedBox(height: 8), _sketchTools(tokens)],
    );
  }

  Widget _sketchTools(AlixTokens tokens) {
    Widget tool(String label, VoidCallback onTap, {bool on = false}) {
      return Padding(
        padding: const EdgeInsets.only(right: 8),
        child: OutlinedButton(
          onPressed: onTap,
          style: OutlinedButton.styleFrom(
            side: BorderSide(color: on ? tokens.bolt : tokens.line),
            foregroundColor: on ? tokens.bolt : tokens.text,
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 4),
            minimumSize: const Size(0, 36),
          ),
          child: Text(
            label,
            style: const TextStyle(fontFamily: _sans, fontSize: 13),
          ),
        ),
      );
    }

    return Row(
      children: [
        tool(
          'Pen',
          () => onSketchTool(SketchTool.pen),
          on: sketch.tool == SketchTool.pen,
        ),
        tool(
          'Eraser',
          () => onSketchTool(SketchTool.eraser),
          on: sketch.tool == SketchTool.eraser,
        ),
        tool('Undo', onSketchUndo),
        tool('Clear', onSketchClear),
      ],
    );
  }

  Widget _body(BuildContext context, ReviewCardModel card, AlixTokens tokens) {
    if (_hasChoices) return _options(tokens);
    if (_isDrawing) return _sketchBody(context, card, tokens);
    if (_blanksAreInputs(card)) return const SizedBox.shrink();
    final answerInQuestion = card.frontSteps.isNotEmpty;
    if (state.mode == ReviewMode.lineByLine &&
        (!state.introducing || revealed)) {
      if (answerInQuestion) return const SizedBox.shrink();
      final visible = state.introducing
          ? card.answerSteps.length
          : revealedLines;
      return _revealSteps(context, card, visible, tokens);
    }
    if (_isTyping && !state.introducing) return _typing(context, card, tokens);
    if (_isExplain) return _explainBody(context, card, tokens);
    if (revealed || checkFeedback != null) {
      if (answerInQuestion) return const SizedBox.shrink();
      if (!card.reshaped) {
        return _answerUnits(context, card.backUnits, tokens);
      }
      return _fullAnswer(context, card, tokens, stanza: true);
    }
    return const SizedBox.shrink();
  }

  void _submitTyped(ReviewCardModel card) {
    onCheck([
      for (var index = 0; index < card.gradeableSteps.length; index++)
        typedControllers[index].text,
    ]);
  }

  /// Every surface that shows a WHOLE answer walks the same steps the
  /// progressive reveal does, so a block step renders as its block on all of
  /// them and not only on the one path that was built for it.
  ///
  /// `stanza` keys on PHYSICAL lines, not steps: a reshaped answer earns its
  /// wider gap from how many lines the author wrote, and a lone two-line
  /// quotation is one step over two of them.
  Widget _fullAnswer(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens, {
    bool stanza = false,
  }) => _revealSteps(
    context,
    card,
    card.answerSteps.length,
    tokens,
    gap: stanza && card.back.length > 1 ? 22 : 6,
  );

  Widget _answerUnits(
    BuildContext context,
    List<ReviewContentUnitModel> units,
    AlixTokens tokens,
  ) {
    final style = TextStyle(
      fontWeight: FontWeight.w500,
      fontSize: 18,
      height: 1.5,
      color: Theme.of(context).colorScheme.onSurface,
    );
    return Column(
      crossAxisAlignment: _blockAlignment(units),
      children: [
        for (final (index, unit) in units.indexed) ...[
          if (index > 0) const SizedBox(height: 10),
          unitWidget(unit, tokens, style, TextAlign.start),
        ],
      ],
    );
  }

  /// Line reveal walks the answer's STEPS, not its physical lines: a
  /// quotation or a table is one step and reveals whole, as its own block
  /// rather than as raw markers.
  Widget _revealSteps(
    BuildContext context,
    ReviewCardModel card,
    int visible,
    AlixTokens tokens, {
    double gap = 6,
  }) {
    final style = TextStyle(
      fontWeight: FontWeight.w500,
      fontSize: 18,
      height: 1.5,
      color: Theme.of(context).colorScheme.onSurface,
    );
    final children = <Widget>[];
    void addGap() {
      if (children.isNotEmpty) children.add(SizedBox(height: gap));
    }

    var fenceIndex = 0;
    var index = 0;
    var prose = true;
    while (index < visible && index < card.answerSteps.length) {
      final step = card.answerSteps[index];
      if (step is ReviewAnswerQuoteModel) {
        addGap();
        children.add(quoteWidget(step.units, tokens, style, TextAlign.start));
        prose = false;
        index++;
        continue;
      }
      if (step is ReviewAnswerTableModel) {
        addGap();
        for (final unit in step.units) {
          if (unit is ReviewTableModel) {
            children.add(tableWidget(unit, tokens, style));
          }
        }
        prose = false;
        index++;
        continue;
      }
      final from = step.backFrom;
      var to = step.backTo;
      index++;
      while (index < visible &&
          index < card.answerSteps.length &&
          card.answerSteps[index] is ReviewAnswerLineModel) {
        to = card.answerSteps[index].backTo;
        index++;
      }
      final lines = card.back.sublist(from, to);
      final runLines = card.backRuns.sublist(from, to);
      fenceIndex = _walkFences(
        lines,
        card.backUnits,
        fenceStart: fenceIndex,
        onFence: (code, unit, closed) {
          addGap();
          prose = false;
          if (closed && unit is ReviewDiagramModel) {
            children.add(diagramWidget(unit, answered: true));
          } else {
            children.add(codeBlock(code, tokens.code));
          }
        },
        onLine: (line) {
          addGap();
          children.add(
            runsOrText(
              line < runLines.length ? runLines[line] : null,
              lines[line],
              style: style,
            ),
          );
        },
      );
    }
    return Column(
      crossAxisAlignment: prose
          ? CrossAxisAlignment.start
          : CrossAxisAlignment.stretch,
      children: children,
    );
  }

  // The ONE fence walk (the same alignment law as the web clients):
  // fence-shaped units arrive in the same document order as the raw fences,
  // the nth fence consumes the nth unit, and a resolved diagram replaces
  // its fence only once the closing marker is within the walked lines; a
  // partial fence stays a code block.
  /// `fenceStart` lets a caller render an answer in several passes (a block
  /// step splits it) without a later pass pairing a fence with an earlier
  /// unit; it returns where the next pass resumes.
  int _walkFences(
    List<String> lines,
    List<ReviewContentUnitModel> units, {
    required void Function(
      List<String> code,
      ReviewContentUnitModel? unit,
      bool closed,
    )
    onFence,
    required void Function(int index) onLine,
    int fenceStart = 0,
  }) {
    final fenceUnits = [
      for (final unit in units)
        if (unit is ReviewCodeModel || unit is ReviewDiagramModel) unit,
    ];
    var fenceIndex = fenceStart;
    var index = 0;
    while (index < lines.length) {
      final opener = _fenceOpener(lines[index]);
      if (opener != null) {
        final code = <String>[];
        index++;
        while (index < lines.length && !_closesFence(lines[index], opener)) {
          code.add(lines[index]);
          index++;
        }
        final closed = index < lines.length;
        if (closed) index++;
        final unit = fenceIndex < fenceUnits.length
            ? fenceUnits[fenceIndex]
            : null;
        fenceIndex++;
        onFence(code, unit, closed);
        continue;
      }
      onLine(index);
      index++;
    }
    return fenceIndex;
  }

  Widget _options(AlixTokens tokens) {
    final options = state.choices ?? const [];
    final optionRuns = state.choiceRuns;
    return Builder(
      builder: (context) {
        final picks = _PicksScope.of(context);
        return Column(
          children: [
            for (final (index, option) in options.indexed) ...[
              if (index > 0) const SizedBox(height: 10),
              _optionRow(
                index,
                option,
                optionRuns != null && index < optionRuns.length
                    ? optionRuns[index]
                    : null,
                tokens,
                picks,
              ),
            ],
          ],
        );
      },
    );
  }

  Widget _optionRow(
    int index,
    String option,
    List<InlineRunModel>? runs,
    AlixTokens tokens,
    _PicksScope picks,
  ) {
    if (_isMulti) return _multiOptionRow(index, option, runs, tokens);
    final feedback = choice;
    final locked = feedback != null;
    Color numberColor = tokens.faint;
    Color textColor = tokens.text;
    Color borderColor = tokens.line;
    Color? fill = Colors.white.withValues(alpha: 0.03);
    double opacity = 1;
    IconData? glyph;
    String? verdict;
    if (feedback != null) {
      final correct = index == feedback.correct;
      final wrong = index == feedback.chosen && !feedback.passed;
      if (correct) {
        numberColor = textColor = borderColor = tokens.good;
        fill = tokens.good.withValues(alpha: 0.12);
        glyph = Icons.check;
        verdict = _verdictCorrect;
      } else if (wrong) {
        numberColor = textColor = borderColor = tokens.again;
        fill = tokens.again.withValues(alpha: 0.13);
        glyph = Icons.close;
        verdict = _verdictWrong;
      } else {
        opacity = 0.45;
      }
    } else if (picks.option == index) {
      numberColor = borderColor = tokens.text;
      fill = Colors.white.withValues(alpha: 0.1);
    }
    return _optionTile(
      index: index,
      option: option,
      runs: runs,
      tokens: tokens,
      numberColor: numberColor,
      textColor: textColor,
      borderColor: borderColor,
      fill: fill,
      opacity: opacity,
      glyph: glyph,
      verdict: verdict,
      locked: locked,
      onTap: () => picks.pickOption(index),
    );
  }

  Widget _multiOptionRow(
    int index,
    String option,
    List<InlineRunModel>? runs,
    AlixTokens tokens,
  ) {
    final feedback = multiChoice;
    final locked = feedback != null;
    Color numberColor = tokens.faint;
    Color textColor = tokens.text;
    Color borderColor = tokens.line;
    Color? fill = Colors.white.withValues(alpha: 0.03);
    double opacity = 1;
    IconData? glyph;
    String? verdict;
    if (feedback != null) {
      final correct = feedback.correct.contains(index);
      final picked = feedback.chosen.contains(index);
      if (correct && picked) {
        numberColor = textColor = borderColor = tokens.good;
        fill = tokens.good.withValues(alpha: 0.12);
        glyph = Icons.check;
        verdict = _verdictCorrect;
      } else if (correct) {
        numberColor = textColor = borderColor = tokens.warn;
        glyph = Icons.priority_high;
        verdict = _verdictCorrectNotPicked;
      } else if (picked) {
        numberColor = textColor = borderColor = tokens.again;
        fill = tokens.again.withValues(alpha: 0.13);
        glyph = Icons.close;
        verdict = _verdictWrong;
      } else {
        opacity = 0.45;
      }
    } else if (multiSelected.contains(index)) {
      numberColor = borderColor = tokens.text;
      fill = Colors.white.withValues(alpha: 0.1);
    }
    return _optionTile(
      index: index,
      option: option,
      runs: runs,
      tokens: tokens,
      numberColor: numberColor,
      textColor: textColor,
      borderColor: borderColor,
      fill: fill,
      opacity: opacity,
      glyph: glyph,
      verdict: verdict,
      locked: locked,
      onTap: () => onToggleChoice(index),
    );
  }

  Widget _optionTile({
    required int index,
    required String option,
    required List<InlineRunModel>? runs,
    required AlixTokens tokens,
    required Color numberColor,
    required Color textColor,
    required Color borderColor,
    required Color? fill,
    required double opacity,
    required IconData? glyph,
    required String? verdict,
    required bool locked,
    required VoidCallback onTap,
  }) {
    final number = Text(
      '${index + 1}',
      style: TextStyle(
        fontFamily: monoFontFamily,
        fontSize: 13.5,
        color: numberColor,
      ),
    );
    final inner = Container(
      constraints: const BoxConstraints(minHeight: 52),
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 13),
      decoration: BoxDecoration(
        color: fill,
        border: Border.all(color: borderColor),
        borderRadius: BorderRadius.circular(12),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: [
          Stack(
            clipBehavior: Clip.none,
            children: [
              Visibility(
                visible: glyph == null,
                maintainSize: true,
                maintainAnimation: true,
                maintainState: true,
                child: number,
              ),
              if (glyph != null)
                Positioned.fill(
                  child: OverflowBox(
                    minWidth: _verdictGlyphSize,
                    maxWidth: _verdictGlyphSize,
                    minHeight: _verdictGlyphSize,
                    maxHeight: _verdictGlyphSize,
                    child: Icon(
                      glyph,
                      size: _verdictGlyphSize,
                      color: numberColor,
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(width: 14),
          Expanded(
            child: runsOrText(
              runs,
              option,
              style: TextStyle(
                fontFamily: monoFontFamily,
                fontSize: 16,
                height: 1.35,
                color: textColor,
              ),
            ),
          ),
        ],
      ),
    );
    if (locked) {
      return Opacity(
        key: ValueKey('option-$index'),
        opacity: opacity,
        child: MergeSemantics(
          child: Semantics(label: verdict, child: inner),
        ),
      );
    }
    return Material(
      key: ValueKey('option-$index'),
      color: Colors.transparent,
      child: InkWell(
        borderRadius: BorderRadius.circular(12),
        onTap: onTap,
        child: inner,
      ),
    );
  }

  Widget _typing(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens,
  ) {
    final feedback = checkFeedback;
    if (feedback != null) {
      return Column(
        children: [
          for (final result in feedback.results) _evidenceLine(result, tokens),
        ],
      );
    }
    final onSurface = Theme.of(context).colorScheme.onSurface;
    // TypeLine reconstructs one gradeable step at a time: the checked prefix
    // stands above, and exactly one field is open. Ordinary Typing is one
    // shot, so it opens every gradeable field at once.
    final progressive = state.mode == ReviewMode.typeLine;
    final fields = progressive ? 1 : card.gradeableSteps.length;
    OutlineInputBorder border(Color color) => OutlineInputBorder(
      borderRadius: BorderRadius.circular(12),
      borderSide: BorderSide(color: color),
    );
    return Column(
      children: [
        for (final result in typelineChecked) _evidenceLine(result, tokens),
        if (progressive && typelineChecked.isNotEmpty)
          const SizedBox(height: 10),
        for (var index = 0; index < fields; index++) ...[
          if (index > 0) const SizedBox(height: 10),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: _cardMeasure),
            child: TextField(
              controller: typedControllers[index],
              textAlign: TextAlign.center,
              style: TextStyle(
                fontFamily: monoFontFamily,
                fontSize: 17,
                color: onSurface,
              ),
              decoration: InputDecoration(
                filled: true,
                fillColor: Colors.white.withValues(alpha: 0.04),
                contentPadding: const EdgeInsets.symmetric(
                  horizontal: 16,
                  vertical: 13,
                ),
                enabledBorder: border(tokens.line),
                focusedBorder: border(tokens.bolt),
                border: border(tokens.line),
              ),
            ),
          ),
        ],
      ],
    );
  }

  Widget _evidenceLine(ReviewTypedResultModel result, AlixTokens tokens) {
    final input = result.input.isEmpty ? '(blank)' : result.input;
    if (result.passed) {
      return Padding(
        padding: const EdgeInsets.symmetric(vertical: 3),
        child: Text.rich(
          TextSpan(
            children: [
              TextSpan(
                text: input,
                style: TextStyle(
                  fontFamily: monoFontFamily,
                  fontWeight: FontWeight.w500,
                  fontSize: 18,
                  color: tokens.good,
                ),
              ),
              TextSpan(
                text: '  ✓',
                style: TextStyle(
                  color: tokens.good,
                  fontWeight: FontWeight.w700,
                  fontSize: 18,
                ),
              ),
            ],
          ),
          textAlign: TextAlign.center,
        ),
      );
    }
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 3),
      child: Column(
        children: [
          Opacity(
            opacity: 0.5,
            child: Text.rich(
              TextSpan(
                children: [
                  TextSpan(
                    text: input,
                    style: TextStyle(
                      fontFamily: monoFontFamily,
                      fontSize: 15,
                      color: tokens.again,
                    ),
                  ),
                  TextSpan(
                    text: '  ✗',
                    style: TextStyle(
                      color: tokens.again,
                      fontWeight: FontWeight.w700,
                      fontSize: 15,
                    ),
                  ),
                ],
              ),
              textAlign: TextAlign.center,
            ),
          ),
          Text(
            result.expected,
            textAlign: TextAlign.center,
            style: TextStyle(
              fontFamily: monoFontFamily,
              fontWeight: FontWeight.w500,
              fontSize: 18,
              color: tokens.good,
            ),
          ),
        ],
      ),
    );
  }

  Widget _explainBody(
    BuildContext context,
    ReviewCardModel card,
    AlixTokens tokens,
  ) {
    if (!revealed) {
      if (!attemptOpen) {
        return Align(
          child: TextButton(
            onPressed: onOpenAttempt,
            child: const Text('type your answer first'),
          ),
        );
      }
      return ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: _cardMeasure),
        child: TextField(
          controller: attemptController,
          minLines: 2,
          maxLines: 5,
          decoration: InputDecoration(
            filled: true,
            fillColor: Colors.black.withValues(alpha: 0.25),
            border: OutlineInputBorder(borderRadius: BorderRadius.circular(12)),
            hintText: 'your answer (stays on this device)',
          ),
        ),
      );
    }
    final points = state.keypoints ?? const [];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (attemptController.text.trim().isNotEmpty) ...[
          _explainLabel('your answer', tokens.dim),
          const SizedBox(height: 6),
          Text(
            attemptController.text.trim(),
            style: TextStyle(color: tokens.text, height: 1.4),
          ),
          const SizedBox(height: 16),
        ],
        _explainLabel('the answer', tokens.dim),
        const SizedBox(height: 6),
        _fullAnswer(context, card, tokens),
        const SizedBox(height: 16),
        _explainLabel('did your answer cover these?', tokens.good, small: true),
        const SizedBox(height: 6),
        for (final (index, point) in points.indexed)
          _keypointRow(
            context,
            index,
            point,
            state.keypointRuns != null && index < state.keypointRuns!.length
                ? state.keypointRuns![index]
                : null,
            tokens,
          ),
      ],
    );
  }

  Widget _explainLabel(String text, Color color, {bool small = false}) {
    return Text(
      text.toUpperCase(),
      style: TextStyle(
        fontFamily: monoFontFamily,
        fontSize: small ? 9.5 : 10.5,
        letterSpacing: 1.4,
        color: color,
      ),
    );
  }

  Widget _keypointRow(
    BuildContext context,
    int index,
    String point,
    List<InlineRunModel>? runs,
    AlixTokens tokens,
  ) {
    final ticked = tickedKeypoints.contains(index);
    return InkWell(
      key: ValueKey('kp-$index'),
      borderRadius: BorderRadius.circular(7),
      onTap: () => onToggleKeypoint(index),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 2),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            SizedBox(
              width: 22,
              child: Text(
                ticked ? '✓' : '▸',
                style: TextStyle(
                  color: tokens.good,
                  fontSize: 15,
                  height: 1.45,
                ),
              ),
            ),
            Expanded(
              child: runsOrText(
                runs,
                point,
                style: TextStyle(
                  color: Theme.of(context).colorScheme.onSurface,
                  height: 1.45,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }


  Widget _legend(BuildContext context, ReviewCardModel card, _PicksScope picks) {
    final centre = _gradesInBar(card, picks)
        ? const <Widget>[]
        : _modeChips(card, picks);
    final inset = keyboardOpen ? MediaQuery.of(context).padding.bottom : 0.0;
    if (centre.isEmpty) return SizedBox(height: inset);
    return Padding(
      padding: EdgeInsets.fromLTRB(12, 10, 12, 12 + inset),
      child: SizedBox(
        width: double.infinity,
        child: Wrap(
          alignment: WrapAlignment.center,
          spacing: 8,
          runSpacing: 8,
          children: centre,
        ),
      ),
    );
  }

  bool _gradeRowShows(ReviewCardModel card) {
    if (state.introducing || _hasChoices) return false;
    if (state.mode == ReviewMode.lineByLine) return _lineDone(card);
    if (_isTyping) return checkFeedback != null;
    return !_isExplain && revealed && state.depth != ReviewDepth.recognize;
  }

  bool _gradesInBar(ReviewCardModel card, _PicksScope picks) =>
      !keyboardOpen && _gradeRowShows(card) && picks.grade == null;

  Widget _gradeBar(BuildContext context, _PicksScope picks) {
    final theme = Theme.of(context);
    final cells = _gradeChips(picks, height: _gradeCellHeight);
    return DecoratedBox(
      key: const ValueKey('grade-bar'),
      decoration: BoxDecoration(
        color: theme.scaffoldBackgroundColor,
        border: Border(top: BorderSide(color: theme.alix.line)),
      ),
      child: SafeArea(
        top: false,
        child: SizedBox(
          height: PickerBottomBar.height,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: Row(
              children: [
                for (final (index, cell) in cells.indexed) ...[
                  if (index > 0) const SizedBox(width: 8),
                  Expanded(child: cell),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _bar(ReviewCardModel card, bool answered, VoidCallback onHide) {
    final tutor = tutorCard;
    final sitting = barOffers;
    final slots = reviewBarSlots(
      answered: answered,
      sitting: ReviewBarOffers(
        context: sitting?.context ?? false,
        hints: sitting?.hints ?? false,
        source: sitting?.source ?? false,
        notes: sitting?.notes ?? false,
      )..absorb(card),
      hasContext: card.hasTopic,
      hasHint:
          onOpenHint != null && !state.introducing && card.hints.isNotEmpty,
      canSkip: onSkip != null,
      hasSource: card.citations.isNotEmpty,
      askLive: serverLive,
      canAsk: tutor != null && _attempted(card),
      hasNotes: card.note.isNotEmpty,
    );
    return ReviewBottomBar(
      slots: [
        for (final slot in slots) (item: slot.item, enabled: slot.enabled),
      ],
      onTap: (item) => switch (item) {
        ReviewBarItem.context =>
          (answered ? onOpenTopicAnswered ?? onOpenTopic : onOpenTopic)(card),
        ReviewBarItem.hint => onOpenHint?.call(card),
        ReviewBarItem.skip => onSkip?.call(),
        ReviewBarItem.source => onOpenSource?.call(card),
        ReviewBarItem.hide => onHide(),
        ReviewBarItem.ask => tutor == null ? null : onOpenTutor(tutor),
        ReviewBarItem.notes => onOpenNotes?.call(card),
      },
    );
  }

  bool _attempted(ReviewCardModel card) {
    if (_hasChoices) return _isMulti ? multiChoice != null : choice != null;
    if (state.introducing) return revealed;
    if (state.mode == ReviewMode.lineByLine) return _lineDone(card);
    if (_isTyping) return checkFeedback != null;
    return revealed;
  }

  ReviewChip _checkChip(_PicksScope picks) {
    final option = picks.option;
    return ReviewChip(
      label: 'Check',
      kind: ReviewChipKind.primary,
      onTap: option == null ? null : () => onChoose(option),
      offBecause: option == null ? 'Pick an option first.' : null,
    );
  }

  List<Widget> _modeChips(ReviewCardModel card, _PicksScope picks) {
    if (state.introducing) {
      if (_hasChoices) {
        if (_isMulti) {
          return multiChoice == null
              ? [
                  ReviewChip(
                    label: 'Submit',
                    kind: ReviewChipKind.primary,
                    onTap: onSubmitChoices,
                  ),
                ]
              : [
                  ReviewChip(
                    label: 'Seen',
                    kind: ReviewChipKind.primary,
                    onTap: onIntroduce,
                  ),
                ];
        }
        return choice == null
            ? [_checkChip(picks)]
            : [
                ReviewChip(
                  label: 'Seen',
                  kind: ReviewChipKind.primary,
                  onTap: onIntroduce,
                ),
              ];
      }
      return revealed
          ? [
              ReviewChip(
                label: 'Seen',
                kind: ReviewChipKind.primary,
                onTap: onIntroduce,
              ),
            ]
          : [
              ReviewChip(
                label: 'Reveal',
                kind: ReviewChipKind.primary,
                onTap: onReveal,
              ),
            ];
    }
    if (_hasChoices) {
      if (_isMulti) {
        final feedback = multiChoice;
        if (feedback == null) {
          return [
            ReviewChip(
              label: 'Submit',
              kind: ReviewChipKind.primary,
              onTap: onSubmitChoices,
            ),
          ];
        }
        return _choiceVerdictChips(feedback.passed);
      }
      final feedback = choice;
      if (feedback == null) return [_checkChip(picks)];
      return _choiceVerdictChips(feedback.passed);
    }
    if (state.mode == ReviewMode.lineByLine) {
      if (!_lineDone(card)) {
        return [
          ReviewChip(
            label: revealedLines == 0 ? 'Reveal' : 'Reveal next',
            kind: ReviewChipKind.primary,
            onTap: onRevealNextLine,
          ),
        ];
      }
      return _gradeTrio(picks);
    }
    if (_isTyping) {
      if (checkFeedback == null) {
        final label = state.mode == ReviewMode.typeLine ? 'Check' : 'Submit';
        return [
          ReviewChip(
            label: label,
            kind: ReviewChipKind.primary,
            onTap: () {
              if (state.mode == ReviewMode.typeLine) {
                onCheck([typedControllers[0].text]);
                return;
              }
              _submitTyped(card);
            },
          ),
        ];
      }
      return _gradeTrio(picks);
    }
    if (_isExplain) {
      if (!revealed) {
        return [
          ReviewChip(
            label: 'Reveal',
            kind: ReviewChipKind.primary,
            onTap: onReveal,
          ),
        ];
      }
      return [_verdictChip()];
    }
    if (!revealed) {
      return [
        ReviewChip(
          label: 'Reveal',
          kind: ReviewChipKind.primary,
          onTap: onReveal,
        ),
      ];
    }
    if (state.depth == ReviewDepth.recognize) {
      return [
        ReviewChip(
          label: 'Knew it',
          kind: ReviewChipKind.passed,
          onTap: () => onGrade(ReviewGrade.pass),
        ),
        ReviewChip(
          label: 'Not yet',
          kind: ReviewChipKind.failed,
          onTap: () => onGrade(ReviewGrade.fail),
        ),
      ];
    }
    return _gradeTrio(picks);
  }

  List<Widget> _choiceVerdictChips(bool passed) {
    return passed
        ? [
            Row(
              children: [
                const Spacer(),
                ReviewChip(
                  label: 'Next',
                  kind: ReviewChipKind.primary,
                  onTap: () => onGrade(ReviewGrade.pass),
                ),
                Expanded(
                  child: Align(
                    alignment: Alignment.centerLeft,
                    child: Padding(
                      padding: const EdgeInsets.only(left: 8),
                      child: ReviewChip(
                        label: 'I guessed',
                        kind: ReviewChipKind.quiet,
                        onTap: () => onGrade(ReviewGrade.fail),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ]
        : [
            ReviewChip(
              label: 'Continue',
              kind: ReviewChipKind.primary,
              onTap: () => onGrade(ReviewGrade.fail),
            ),
          ];
  }

  List<Widget> _gradeTrio(_PicksScope picks) {
    final picked = picks.grade;
    if (picked != null) {
      return [
        ReviewChip(
          label: 'Next',
          kind: ReviewChipKind.primary,
          onTap: () => onGrade(picked),
        ),
      ];
    }
    return [_EqualRow(children: _gradeChips(picks))];
  }

  List<Widget> _gradeChips(_PicksScope picks, {double? height}) => [
    ReviewChip(
      label: 'Missed it',
      kind: ReviewChipKind.failed,
      dense: true,
      height: height,
      onTap: () => picks.pickGrade(ReviewGrade.fail),
    ),
    ReviewChip(
      label: 'Partly',
      kind: ReviewChipKind.partly,
      dense: true,
      height: height,
      onTap: () => picks.pickGrade(ReviewGrade.partial),
    ),
    ReviewChip(
      label: 'Got it',
      kind: ReviewChipKind.passed,
      dense: true,
      height: height,
      onTap: () => picks.pickGrade(ReviewGrade.pass),
      offBecause: hintOpened
          ? 'A hint was opened, so the top grade is off for this card.'
          : null,
    ),
  ];

  Widget _verdictChip() {
    final (label, kind) = switch (verdictGrade) {
      ReviewGrade.fail => ('Failed', ReviewChipKind.failedVerdict),
      ReviewGrade.partial => ('Partly', ReviewChipKind.partialVerdict),
      ReviewGrade.pass => ('Passed', ReviewChipKind.passedVerdict),
    };
    return ReviewChip(
      label: label,
      kind: kind,
      onTap: () => onGrade(verdictGrade),
    );
  }
}

String? _fenceOpener(String line) {
  final trimmed = line.trim();
  final ch = trimmed.startsWith('```')
      ? '`'
      : trimmed.startsWith('~~~')
      ? '~'
      : null;
  if (ch == null) return null;
  var run = 3;
  while (run < trimmed.length && trimmed[run] == ch) {
    run++;
  }
  return trimmed.substring(0, run);
}

bool _closesFence(String line, String opener) {
  final trimmed = line.trim();
  return trimmed.length >= opener.length &&
      trimmed.codeUnits.every((unit) => unit == opener.codeUnitAt(0));
}

enum ReviewChipKind {
  base,
  primary,
  failed,
  partly,
  passed,
  quiet,
  failedVerdict,
  partialVerdict,
  passedVerdict,
}

class ReviewChip extends StatelessWidget {
  const ReviewChip({
    super.key,
    required this.label,
    required this.kind,
    this.onTap,
    this.dense = false,
    this.height,
    this.offBecause,
  });

  final String label;
  final ReviewChipKind kind;
  final VoidCallback? onTap;
  final bool dense;
  final double? height;
  final String? offBecause;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final tokens = theme.alix;
    Color? fill;
    Color borderColor = Colors.transparent;
    late final Color foreground;
    FontWeight weight = FontWeight.w600;
    switch (kind) {
      case ReviewChipKind.base:
        borderColor = tokens.line;
        foreground = tokens.text;
      case ReviewChipKind.primary:
        fill = theme.colorScheme.primary;
        borderColor = theme.colorScheme.primary;
        foreground = theme.colorScheme.onPrimary;
      case ReviewChipKind.failed:
        fill = tokens.again.withValues(alpha: 0.12);
        borderColor = tokens.again.withValues(alpha: 0.42);
        foreground = tokens.again;
      case ReviewChipKind.partly:
        fill = tokens.warn.withValues(alpha: 0.14);
        borderColor = tokens.warn.withValues(alpha: 0.42);
        foreground = tokens.warn;
      case ReviewChipKind.passed:
        fill = tokens.good.withValues(alpha: 0.13);
        borderColor = tokens.good.withValues(alpha: 0.42);
        foreground = tokens.good;
      case ReviewChipKind.quiet:
        foreground = tokens.dim;
        weight = FontWeight.w400;
      case ReviewChipKind.failedVerdict:
        fill = tokens.again;
        borderColor = tokens.again;
        foreground = theme.colorScheme.surface;
      case ReviewChipKind.partialVerdict:
        fill = tokens.warn;
        borderColor = tokens.warn;
        foreground = theme.colorScheme.surface;
      case ReviewChipKind.passedVerdict:
        fill = tokens.good;
        borderColor = tokens.good;
        foreground = theme.colorScheme.surface;
    }
    final reason = offBecause;
    final height = this.height;
    final text = Text(
      label,
      textAlign: TextAlign.center,
      style: TextStyle(
        fontFamily: _sans,
        fontWeight: weight,
        fontSize: 14,
        color: foreground,
      ),
    );
    final chip = Material(
      color: fill ?? Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(10),
        side: BorderSide(color: borderColor),
      ),
      child: InkWell(
        onTap: reason == null ? onTap : null,
        borderRadius: BorderRadius.circular(10),
        child: Padding(
          padding: EdgeInsets.symmetric(
            horizontal: dense ? 6 : 15,
            vertical: height == null ? 11 : 0,
          ),
          child: height == null
              ? text
              : SizedBox(
                  height: height,
                  child: Center(
                    child: FittedBox(fit: BoxFit.scaleDown, child: text),
                  ),
                ),
        ),
      ),
    );
    if (reason == null) return chip;
    return Semantics(
      container: true,
      button: true,
      enabled: false,
      label: label,
      hint: reason,
      excludeSemantics: true,
      child: Tooltip(
        message: reason,
        triggerMode: TooltipTriggerMode.tap,
        showDuration: const Duration(seconds: 4),
        constraints: const BoxConstraints(maxWidth: 232),
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
        decoration: BoxDecoration(
          color: theme.scaffoldBackgroundColor,
          border: Border.all(color: tokens.line),
          borderRadius: BorderRadius.circular(8),
        ),
        textStyle: TextStyle(
          fontFamily: _sans,
          fontSize: 13,
          height: 1.4,
          color: tokens.text,
        ),
        positionDelegate: (position) => positionDependentBox(
          size: position.overlaySize,
          childSize: position.tooltipSize,
          target: position.target,
          verticalOffset: position.targetSize.height / 2 + 6,
          preferBelow: false,
        ),
        child: Opacity(opacity: 0.38, child: chip),
      ),
    );
  }
}

/// Shares the body's height out again when a region's content changes
/// height without a rebuild of the card, as a typed attempt does.
class _CardBody extends StatelessWidget {
  const _CardBody({
    required this.questionFirst,
    required this.question,
    required this.divider,
    required this.answer,
  });

  final bool questionFirst;
  final Widget question;
  final Widget divider;
  final Widget answer;

  @override
  Widget build(BuildContext context) {
    return NotificationListener<SizeChangedLayoutNotification>(
      onNotification: (_) {
        // The notification arrives during layout, where the body may not
        // be marked.
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (context.mounted) context.findRenderObject()?.markNeedsLayout();
        });
        return true;
      },
      child: _CardBodyLayout(
        key: const ValueKey('card-body'),
        questionFirst: questionFirst,
        question: question,
        divider: divider,
        answer: answer,
      ),
    );
  }
}

TextStyle _questionStyle(BuildContext context) => TextStyle(
  fontFamily: _sans,
  fontWeight: FontWeight.w600,
  fontSize: 23,
  height: 1.4,
  color: Theme.of(context).colorScheme.onSurface,
);

/// A topic met for the first time, in the card's place: its heading as the
/// question, its prose as the answer, and Next, which is off until the prose
/// was on screen to its end.
class _TopicPage extends StatefulWidget {
  const _TopicPage({
    super.key,
    required this.onRead,
    required this.question,
    required this.divider,
    required this.answer,
  });

  final VoidCallback onRead;
  final Widget question;
  final Widget divider;
  final Widget answer;

  @override
  State<_TopicPage> createState() => _TopicPageState();
}

class _TopicPageState extends State<_TopicPage> {
  bool _seenToEnd = false;

  bool _note(ScrollMetrics metrics) {
    if (_seenToEnd ||
        metrics.axis != Axis.vertical ||
        !metrics.hasContentDimensions ||
        metrics.pixels < metrics.maxScrollExtent - 4) {
      return false;
    }
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) setState(() => _seenToEnd = true);
    });
    return false;
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      key: const ValueKey('topic-page'),
      children: [
        Expanded(
          child: _CardBody(
            questionFirst: false,
            question: widget.question,
            divider: widget.divider,
            answer: NotificationListener<ScrollMetricsNotification>(
              onNotification: (n) => _note(n.metrics),
              child: NotificationListener<ScrollNotification>(
                onNotification: (n) => _note(n.metrics),
                child: widget.answer,
              ),
            ),
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(12, 10, 12, 12),
          child: ReviewChip(
            label: 'Next',
            kind: ReviewChipKind.primary,
            onTap: _seenToEnd ? widget.onRead : null,
            offBecause: _seenToEnd ? null : 'Read to the end first.',
          ),
        ),
        ReviewBottomBar(slots: const [], onTap: (_) {}),
      ],
    );
  }
}

/// The card body: question, divider and answer share its height. The
/// question takes what it needs out of the room the answer is not using, and
/// yields only down to [_regionFloor] of the body. With [questionFirst] the
/// answer is the one that yields, down to the same floor.
class _CardBodyLayout extends MultiChildRenderObjectWidget {
  _CardBodyLayout({
    super.key,
    required this.questionFirst,
    required Widget question,
    required Widget divider,
    required Widget answer,
  }) : super(children: [question, divider, answer]);

  final bool questionFirst;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderCardBody(questionFirst);

  // The children are laid out tight, so a child whose content changed does
  // not ask the body to share the height out again.
  @override
  void updateRenderObject(BuildContext context, _RenderCardBody renderObject) {
    renderObject
      ..questionFirst = questionFirst
      ..markNeedsLayout();
  }
}

const double _regionFloor = 0.38;
const double _answeredQuestionOpacity = 0.62;
const double _questionCodeSize = 17;
const double _verdictGlyphSize = 16;
const String _verdictCorrect = 'Correct';
const String _verdictWrong = 'Wrong';
const String _verdictCorrectNotPicked = 'Correct, not picked';
const double _gradeCellHeight = 48;
const double _recallCueSize = 28;
const double _recallCueMargin = 16;

class _CardBodyParentData extends ContainerBoxParentData<RenderBox> {
  double? height;
}

/// The content a region scrolls; the card body reads its height from here.
class _RegionContent extends SingleChildRenderObjectWidget {
  const _RegionContent({super.child});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderRegionContent();
}

class _RenderRegionContent extends RenderProxyBox {
  double height = 0;

  @override
  void performLayout() {
    super.performLayout();
    height = size.height;
  }
}

class _RenderCardBody extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _CardBodyParentData>,
        RenderBoxContainerDefaultsMixin<RenderBox, _CardBodyParentData> {
  _RenderCardBody(this._questionFirst);

  bool _questionFirst;
  set questionFirst(bool value) {
    if (value == _questionFirst) return;
    _questionFirst = value;
    markNeedsLayout();
  }

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _CardBodyParentData) {
      child.parentData = _CardBodyParentData();
    }
  }

  // A region is measured at the height it already has: laid out at any
  // other height, its scroll view would clamp the reader's offset.
  double _need(RenderBox region, double width, double available) {
    final held = (region.parentData! as _CardBodyParentData).height;
    region.layout(
      BoxConstraints.tight(
        Size(width, held == null ? available : math.min(held, available)),
      ),
    );
    return math.min(_contentHeight(region), available);
  }

  double _contentHeight(RenderObject region) {
    double? height;
    void visit(RenderObject node) {
      if (height != null) return;
      if (node is _RenderRegionContent) {
        height = node.height;
        return;
      }
      node.visitChildren(visit);
    }

    visit(region);
    return height ?? 0;
  }

  @override
  void performLayout() {
    final width = constraints.maxWidth;
    final body = constraints.maxHeight;
    final question = firstChild!;
    final divider = childAfter(question)!;
    final answer = childAfter(divider)!;

    divider.layout(
      BoxConstraints(minWidth: width, maxWidth: width, maxHeight: body),
      parentUsesSize: true,
    );
    final available = body - divider.size.height;
    final questionNeed = _need(question, width, available);
    final answerNeed = _need(answer, width, available);

    final floor = body * _regionFloor;
    final double questionHeight = _questionFirst
        ? math.min(questionNeed, available - math.min(answerNeed, floor))
        : (available - answerNeed).clamp(
            math.min(questionNeed, floor),
            questionNeed,
          );
    final answerHeight = available - questionHeight;

    var top = 0.0;
    void place(RenderBox child, double height) {
      child.layout(BoxConstraints.tight(Size(width, height)));
      (child.parentData! as _CardBodyParentData)
        ..offset = Offset(0, top)
        ..height = height;
      top += height;
    }

    place(question, questionHeight);
    place(divider, divider.size.height);
    place(answer, answerHeight);
    size = Size(width, body);
  }

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);
}

/// Fades the edge of its scrollable child that hides content, with a chevron
/// under the fade while content extends below the viewport.
class ScrollWithMoreHint extends StatefulWidget {
  const ScrollWithMoreHint({super.key, required this.child});

  final Widget child;

  @override
  State<ScrollWithMoreHint> createState() => _ScrollWithMoreHintState();
}

class _ScrollWithMoreHintState extends State<ScrollWithMoreHint> {
  final ScrollController _controller = ScrollController();
  bool _moreBelow = false;
  bool _moreAbove = false;

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _update(ScrollMetrics metrics) {
    if (metrics.axis != Axis.vertical) return;
    final more =
        metrics.hasContentDimensions &&
        metrics.maxScrollExtent > 4 &&
        metrics.pixels < metrics.maxScrollExtent - 4;
    final above = metrics.hasContentDimensions && metrics.pixels > 4;
    if (more == _moreBelow && above == _moreAbove) return;
    setState(() {
      _moreBelow = more;
      _moreAbove = above;
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return PrimaryScrollController(
      controller: _controller,
      child: NotificationListener<ScrollMetricsNotification>(
        onNotification: (n) {
          _update(n.metrics);
          return false;
        },
        child: NotificationListener<ScrollNotification>(
          onNotification: (n) {
            _update(n.metrics);
            return false;
          },
          child: Stack(
            children: [
              _EdgeFade(
                above: _moreAbove,
                below: _moreBelow,
                child: widget.child,
              ),
              Positioned(
                left: 0,
                right: 0,
                bottom: 0,
                child: IgnorePointer(
                  child: AnimatedOpacity(
                    key: const ValueKey('more-below'),
                    opacity: _moreBelow ? 1 : 0,
                    duration: const Duration(milliseconds: 150),
                    child: Center(
                      child: CustomPaint(
                        size: const Size(14, _chevronBand),
                        painter: _ChevronPainter(theme.alix.faint),
                      ),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

const double _fadeBand = 36;
const double _chevronBand = 12;

class _CardPicks extends StatefulWidget {
  const _CardPicks({required this.served, required this.child});

  final int served;
  final Widget child;

  @override
  State<_CardPicks> createState() => _CardPicksState();
}

class _CardPicksState extends State<_CardPicks> {
  int? _option;
  ReviewGrade? _grade;

  @override
  void didUpdateWidget(_CardPicks old) {
    super.didUpdateWidget(old);
    if (widget.served != old.served) {
      _option = null;
      _grade = null;
    }
  }

  @override
  Widget build(BuildContext context) => _PicksScope(
    option: _option,
    grade: _grade,
    pickOption: (index) => setState(() => _option = index),
    pickGrade: (grade) => setState(() => _grade = grade),
    child: widget.child,
  );
}

class _PicksScope extends InheritedWidget {
  const _PicksScope({
    required this.option,
    required this.grade,
    required this.pickOption,
    required this.pickGrade,
    required super.child,
  });

  final int? option;
  final ReviewGrade? grade;
  final ValueChanged<int> pickOption;
  final ValueChanged<ReviewGrade> pickGrade;

  static _PicksScope of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<_PicksScope>()!;

  @override
  bool updateShouldNotify(_PicksScope old) =>
      option != old.option || grade != old.grade;
}

/// Whether an answered cloze card shows its blanks unfilled again; ends
/// with the card.
class _BlanksHide extends StatefulWidget {
  const _BlanksHide({
    required this.served,
    required this.answered,
    required this.builder,
  });

  final int served;
  final bool answered;
  final Widget Function(BuildContext context, bool hidden, VoidCallback toggle)
  builder;

  @override
  State<_BlanksHide> createState() => _BlanksHideState();
}

class _BlanksHideState extends State<_BlanksHide> {
  bool _hidden = false;

  @override
  void didUpdateWidget(_BlanksHide old) {
    super.didUpdateWidget(old);
    if (widget.served != old.served || !widget.answered) _hidden = false;
  }

  @override
  Widget build(BuildContext context) => widget.builder(
    context,
    _hidden && widget.answered,
    () => setState(() => _hidden = !_hidden),
  );
}

/// Paints its child with the edges that hide content faded to nothing; with
/// neither edge set it paints the child directly, without a layer.
class _EdgeFade extends SingleChildRenderObjectWidget {
  const _EdgeFade({required this.above, required this.below, super.child});

  final bool above;
  final bool below;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderEdgeFade(above, below);

  @override
  void updateRenderObject(BuildContext context, _RenderEdgeFade renderObject) {
    renderObject.setEdges(above, below);
  }
}

class _RenderEdgeFade extends RenderProxyBox {
  _RenderEdgeFade(this._above, this._below);

  bool _above;
  bool _below;

  void setEdges(bool above, bool below) {
    if (above == _above && below == _below) return;
    _above = above;
    _below = below;
    markNeedsCompositingBitsUpdate();
    markNeedsPaint();
  }

  bool get _fades => _above || _below;

  @override
  bool get alwaysNeedsCompositing => child != null && _fades;

  @override
  void paint(PaintingContext context, Offset offset) {
    if (child == null || !_fades) {
      layer = null;
      super.paint(context, offset);
      return;
    }
    const shown = Color(0xFFFFFFFF);
    const hidden = Color(0x00FFFFFF);
    final height = size.height < 1 ? 1.0 : size.height;
    final fade = (_fadeBand / height).clamp(0.0, 0.5);
    final clear = (_chevronBand / height).clamp(0.0, fade);
    final mask = (layer as ShaderMaskLayer?) ?? ShaderMaskLayer();
    mask
      ..shader = LinearGradient(
        begin: Alignment.topCenter,
        end: Alignment.bottomCenter,
        colors: [
          _above ? hidden : shown,
          shown,
          shown,
          _below ? hidden : shown,
          _below ? hidden : shown,
        ],
        stops: [0, fade, 1 - fade, 1 - clear, 1],
      ).createShader(Offset.zero & size)
      ..maskRect = offset & size
      ..blendMode = BlendMode.dstIn;
    layer = mask;
    context.pushLayer(mask, super.paint, offset);
  }
}

class _ChevronPainter extends CustomPainter {
  _ChevronPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawPath(
      Path()
        ..moveTo(1, 2)
        ..lineTo(size.width / 2, 8)
        ..lineTo(size.width - 1, 2),
      Paint()
        ..color = color
        ..strokeWidth = 1.6
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round,
    );
  }

  @override
  bool shouldRepaint(_ChevronPainter oldDelegate) => oldDelegate.color != color;
}

void _walkContextBlocks(
  List<String> lines,
  List<ReviewContentUnitModel> units, {
  required void Function(
    List<String> source,
    ReviewContentUnitModel? unit,
    bool closed,
  )
  onBlock,
  required void Function(int index) onLine,
}) {
  var unitIndex = 0;
  var index = 0;
  while (index < lines.length) {
    if (lines[index].trim() == r'$$') {
      var close = index + 1;
      while (close < lines.length && lines[close].trim() != r'$$') {
        close++;
      }
      if (close < lines.length) {
        final source = lines.sublist(index + 1, close);
        if (source.any((line) => line.trim().isNotEmpty)) {
          final unit = unitIndex < units.length ? units[unitIndex] : null;
          unitIndex++;
          onBlock(source, unit, true);
        }
        index = close + 1;
        continue;
      }
    }

    final opener = _fenceOpener(lines[index]);
    if (opener != null) {
      final source = <String>[];
      index++;
      while (index < lines.length && !_closesFence(lines[index], opener)) {
        source.add(lines[index]);
        index++;
      }
      final closed = index < lines.length;
      if (closed) index++;
      final unit = unitIndex < units.length ? units[unitIndex] : null;
      unitIndex++;
      onBlock(source, unit, closed);
      continue;
    }

    onLine(index);
    index++;
  }
}

TextStyle _topicProseStyle(ThemeData theme, AlixTokens tokens) {
  return theme.textTheme.bodyMedium?.copyWith(color: tokens.text, height: 1.45) ??
      TextStyle(color: tokens.text, height: 1.45);
}

/// The topic's prose after its heading (line 0): consecutive plain lines
/// are one paragraph (a hard wrap is a space, as in Markdown), a blank line
/// ends it, a closed fence is a code block, a closed `$$` block its diagram,
/// the labelling context's walk.
List<Widget> _topicProse(
  ReviewCardModel card,
  AlixTokens tokens,
  TextStyle style,
) {
  final children = <Widget>[];
  void add(Widget widget) {
    children.add(const SizedBox(height: 8));
    children.add(widget);
  }

  final textParts = <String>[];
  final runParts = <List<InlineRunModel>?>[];
  void flush() {
    if (textParts.isEmpty) return;
    final runs = runParts.contains(null)
        ? null
        : _joinRunLines(runParts.cast<List<InlineRunModel>>());
    add(runsOrText(runs, textParts.join(' '), style: style));
    textParts.clear();
    runParts.clear();
  }

  final body = card.topic.isEmpty ? const <String>[] : card.topic.sublist(1);
  _walkContextBlocks(
    body,
    card.topicUnits,
    onBlock: (source, unit, closed) {
      flush();
      if (closed && unit is ReviewDiagramModel) {
        add(diagramWidget(unit, answered: true));
      } else if (closed && unit is ReviewSentenceModel) {
        add(runsOrText(unit.runs, unit.text, style: style));
      } else {
        add(codeBlock(source, tokens.code));
      }
    },
    onLine: (index) {
      final at = index + 1;
      final line = card.topic[at];
      if (line.trim().isEmpty) {
        flush();
        return;
      }
      textParts.add(line);
      runParts.add(
        at < card.topicRuns.length ? card.topicRuns[at] : null,
      );
    },
  );
  flush();
  return children;
}

List<InlineRunModel> _joinRunLines(List<List<InlineRunModel>> lines) {
  const space = InlineRunModel(
    text: ' ',
    bold: false,
    italic: false,
    code: false,
  );
  return [
    for (final (index, runs) in lines.indexed) ...[
      if (index > 0) space,
      ...runs,
    ],
  ];
}

enum ReviewHelpMode { topic, hint }

Future<void> showReviewHelpSheet(
  BuildContext context,
  ReviewCardModel card, {
  required ReviewHelpMode initialMode,
  required bool offerHints,
  required ValueGetter<int> openedHints,
  required bool Function() onOpenHint,
  required VoidCallback onNextHint,
}) {
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (_) => !offerHints || card.hints.isEmpty
        ? TopicSheet(card: card)
        : ReviewHelpSheet(
            card: card,
            initialMode: initialMode,
            offerHints: offerHints,
            openedHints: openedHints,
            onOpenHint: onOpenHint,
            onNextHint: onNextHint,
          ),
  );
}

class TopicSheet extends StatelessWidget {
  const TopicSheet({super.key, required this.card});

  final ReviewCardModel card;

  @override
  Widget build(BuildContext context) => ReviewHelpSheet(
    card: card,
    initialMode: ReviewHelpMode.topic,
    offerHints: false,
    openedHints: () => 0,
    onOpenHint: () => false,
    onNextHint: () {},
  );
}

Future<void> showTopicSheet(BuildContext context, ReviewCardModel card) {
  return showReviewHelpSheet(
    context,
    card,
    initialMode: ReviewHelpMode.topic,
    offerHints: false,
    openedHints: () => 0,
    onOpenHint: () => false,
    onNextHint: () {},
  );
}

class ReviewHelpSheet extends StatefulWidget {
  const ReviewHelpSheet({
    super.key,
    required this.card,
    required this.initialMode,
    required this.offerHints,
    required this.openedHints,
    required this.onOpenHint,
    required this.onNextHint,
  });

  final ReviewCardModel card;
  final ReviewHelpMode initialMode;
  final bool offerHints;
  final ValueGetter<int> openedHints;
  final bool Function() onOpenHint;
  final VoidCallback onNextHint;

  @override
  State<ReviewHelpSheet> createState() => _ReviewHelpSheetState();
}

class _ReviewHelpSheetState extends State<ReviewHelpSheet> {
  late ReviewHelpMode _mode = widget.initialMode;

  void _select(ReviewHelpMode mode) {
    if (mode == _mode) return;
    if (mode == ReviewHelpMode.hint &&
        widget.openedHints() == 0 &&
        !widget.onOpenHint()) {
      return;
    }
    setState(() => _mode = mode);
  }

  void _nextHint() {
    widget.onNextHint();
    setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final tokens = theme.alix;
    final card = widget.card;
    final hints = widget.openedHints();
    final opened = hints < card.hints.length ? hints : card.hints.length;
    final selector =
        widget.offerHints && card.hasTopic && card.hints.isNotEmpty;
    final title = _mode == ReviewHelpMode.topic
        ? card.topicTitle
        : 'Hints';
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(8, 8, 8, 20),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.all(12),
              child: Text(
                title,
                key: ValueKey(
                  _mode == ReviewHelpMode.topic
                      ? 'topic-sheet-title'
                      : 'hint-sheet-title',
                ),
                style: theme.textTheme.titleMedium,
              ),
            ),
            if (selector) ...[
              const SizedBox(height: 4),
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 12),
                child: Wrap(
                key: const ValueKey('review-help-mode-selector'),
                spacing: 8,
                children: [
                  ReviewChip(
                    key: const ValueKey('review-help-context'),
                    label: 'Context',
                    kind: _mode == ReviewHelpMode.topic
                        ? ReviewChipKind.base
                        : ReviewChipKind.quiet,
                    onTap: () => _select(ReviewHelpMode.topic),
                  ),
                  ReviewChip(
                    key: const ValueKey('review-help-hint'),
                    label: 'Hint',
                    kind: _mode == ReviewHelpMode.hint
                        ? ReviewChipKind.base
                        : ReviewChipKind.quiet,
                    onTap: () => _select(ReviewHelpMode.hint),
                  ),
                ],
                ),
              ),
              const SizedBox(height: 6),
            ],
            Flexible(
              child: ScrollWithMoreHint(
                child: SingleChildScrollView(
                  primary: true,
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: _mode == ReviewHelpMode.topic
                        ? _topicProse(
                            card,
                            tokens,
                            _topicProseStyle(theme, tokens),
                          )
                        : [
                            for (var index = 0; index < opened; index++) ...[
                              if (index > 0) ...[
                                const SizedBox(height: 14),
                                Divider(color: tokens.line),
                                const SizedBox(height: 14),
                              ],
                              KeyedSubtree(
                                key: ValueKey('opened-hint-$index'),
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.stretch,
                                  children: [
                                    for (
                                      var unitIndex = 0;
                                      unitIndex < card.hints[index].length;
                                      unitIndex++
                                    ) ...[
                                      if (unitIndex > 0)
                                        const SizedBox(height: 10),
                                      unitWidget(
                                        card.hints[index][unitIndex],
                                        tokens,
                                        _topicProseStyle(theme, tokens),
                                        TextAlign.start,
                                      ),
                                    ],
                                  ],
                                ),
                              ),
                            ],
                            if (opened < card.hints.length) ...[
                              const SizedBox(height: 18),
                              Align(
                                alignment: Alignment.centerLeft,
                                child: ReviewChip(
                                  key: const ValueKey('next-hint'),
                                  label: 'Next hint',
                                  kind: ReviewChipKind.primary,
                                  onTap: _nextHint,
                                ),
                              ),
                            ],
                          ],
                  ),
                ),
              ),
            ),
            SizedBox(
              height: 48,
              child: TextButton(
                key: const ValueKey('topic-sheet-close'),
                onPressed: () => Navigator.of(context).pop(),
                style: TextButton.styleFrom(foregroundColor: tokens.dim),
                child: const Text('Close'),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

Widget _lineWidth(double inset, Widget child) {
  return Builder(
    builder: (context) {
      final outer =
          CodeLineWidth.maybeOf(context) ??
          MediaQuery.sizeOf(context).width.clamp(0.0, _cardMeasure);
      return CodeLineWidth(width: outer - inset, child: child);
    },
  );
}

Widget reviewNoteBody(ReviewNoteModel entry, AlixTokens tokens) {
  final body = TextStyle(color: tokens.dim, fontSize: 15, height: 1.4);
  return Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      for (final (index, note) in entry.units.indexed) ...[
        if (index > 0) const SizedBox(height: 10),
        switch (note) {
          ReviewSentenceModel(:final text, :final runs) => _lineWidth(
            0,
            runsOrText(runs, text, style: body, wholeCode: true),
          ),
          ReviewCodeModel(:final lines) => codeBlock(lines, tokens.code),
          ReviewDiagramModel() => diagramWidget(note, answered: true),
          ReviewChecklistModel(:final items) => checklistWidget(
            items,
            tokens,
            body,
            TextAlign.start,
          ),
          ReviewTableModel() => tableWidget(note, tokens, body),
          ReviewQuoteModel(:final units) => quoteWidget(
            units,
            tokens,
            body,
            TextAlign.start,
          ),
        },
      ],
    ],
  );
}

enum ReviewAnswerSheetView { hide, source }

const double _hideSheetLeastHeight = 160;

Future<void> showHideSheet(
  BuildContext answerContext, {
  List<ReviewCitationModel> citations = const [],
  ReviewAnswerSheetView view = ReviewAnswerSheetView.hide,
}) {
  final box = answerContext.findRenderObject() as RenderBox?;
  if (box == null) return Future.value();
  final screenHeight = MediaQuery.sizeOf(answerContext).height;
  final sourceTop = MediaQuery.paddingOf(answerContext).top + kToolbarHeight;
  final lowest = math.max(sourceTop, screenHeight - _hideSheetLeastHeight);
  final top = view == ReviewAnswerSheetView.source
      ? sourceTop
      : box.localToGlobal(Offset.zero).dy.clamp(sourceTop, lowest);
  final theme = Theme.of(answerContext);
  return showModalBottomSheet<void>(
    context: answerContext,
    isScrollControlled: true,
    isDismissible: view != ReviewAnswerSheetView.hide,
    barrierColor: Colors.transparent,
    backgroundColor: Color.alphaBlend(
      theme.alix.line,
      theme.scaffoldBackgroundColor,
    ),
    builder: (_) => HideSheet(
      height: screenHeight - top,
      citations: citations,
      view: view,
    ),
  );
}

/// One sheet over a revealed answer, in one of two views. Hide covers the
/// answer from its top edge down for a self-test; Source shows the card's
/// citations from the top bar down.
class HideSheet extends StatelessWidget {
  const HideSheet({
    super.key,
    required this.height,
    this.citations = const [],
    this.view = ReviewAnswerSheetView.hide,
  });

  final double height;
  final List<ReviewCitationModel> citations;
  final ReviewAnswerSheetView view;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final tokens = theme.alix;
    final hiding = view == ReviewAnswerSheetView.hide;
    return GestureDetector(
      key: const ValueKey('hide-sheet'),
      behavior: HitTestBehavior.opaque,
      child: SizedBox(
        height: height,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(8, 8, 8, 20),
          child: Column(
            children: [
              if (height >= _hideSheetLeastHeight)
                SizedBox(
                  key: const ValueKey('answer-sheet-header'),
                  height: 48,
                  child: Center(
                    child: Text(
                      hiding ? 'Hide' : 'Source',
                      style: theme.textTheme.titleMedium,
                    ),
                  ),
                ),
              Expanded(
                child: hiding
                    ? Center(
                        key: const ValueKey('hide-sheet-hide-view'),
                        child: Icon(
                          Icons.visibility_off_outlined,
                          size: 40,
                          color: tokens.dim,
                          semanticLabel: 'Answer hidden',
                        ),
                      )
                    : _SourceSheet(citations: citations),
              ),
              SizedBox(
                width: double.infinity,
                height: 48,
                child: TextButton(
                  key: const ValueKey('hide-sheet-close'),
                  onPressed: () => Navigator.of(context).pop(),
                  style: TextButton.styleFrom(foregroundColor: tokens.dim),
                  child: const Text('Close'),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SourceSheet extends StatelessWidget {
  const _SourceSheet({required this.citations});

  final List<ReviewCitationModel> citations;

  @override
  Widget build(BuildContext context) {
    final tokens = Theme.of(context).alix;
    return ScrollWithMoreHint(
      child: SingleChildScrollView(
        key: const ValueKey('source-sheet'),
        primary: true,
        padding: const EdgeInsets.fromLTRB(12, 4, 12, 12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (var index = 0; index < citations.length; index++) ...[
              if (index > 0) const SizedBox(height: 12),
              _citation(tokens, citations[index], index),
            ],
          ],
        ),
      ),
    );
  }

  Widget _citation(AlixTokens tokens, ReviewCitationModel citation, int index) {
    final excerpt = citation.excerpt;
    if (excerpt == null) {
      return sourceExcerptError(
        tokens,
        citation.error ?? 'No source excerpt for ${citation.locator}',
        key: ValueKey(index == 0 ? 'source-error' : 'source-error-$index'),
      );
    }
    return sourceExcerptBlock(
      tokens,
      path: excerpt.path,
      lines: [for (final line in excerpt.lines) (line.number, line.text)],
      truncated: excerpt.truncated,
      prose: excerpt.prose,
    );
  }
}

class _EqualRow extends MultiChildRenderObjectWidget {
  const _EqualRow({required super.children});

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderEqualRow();
}

class _EqualRowParentData extends ContainerBoxParentData<RenderBox> {}

class _RenderEqualRow extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _EqualRowParentData>,
        RenderBoxContainerDefaultsMixin<RenderBox, _EqualRowParentData> {
  static const double _gap = 6;

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _EqualRowParentData) {
      child.parentData = _EqualRowParentData();
    }
  }

  @override
  void performLayout() {
    final children = getChildrenAsList();
    var widest = 0.0;
    for (final child in children) {
      final width = child.getMaxIntrinsicWidth(double.infinity);
      if (width > widest) widest = width;
    }
    final row = widest * children.length + _gap * (children.length - 1);
    final inRow = row <= constraints.maxWidth;
    final cell = inRow ? widest : constraints.maxWidth;
    var x = 0.0;
    var y = 0.0;
    var lineHeight = 0.0;
    for (final child in children) {
      child.layout(BoxConstraints.tightFor(width: cell), parentUsesSize: true);
      (child.parentData! as _EqualRowParentData).offset = Offset(x, y);
      if (inRow) {
        x += cell + _gap;
        if (child.size.height > lineHeight) lineHeight = child.size.height;
      } else {
        y += child.size.height + _gap;
      }
    }
    size = constraints.constrain(
      inRow ? Size(row, lineHeight) : Size(cell, y - _gap),
    );
  }

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);
}
