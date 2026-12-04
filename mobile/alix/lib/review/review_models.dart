import 'package:alix_mobile/shared/inline_models.dart';

enum ReviewDepth { recognize, recall, reconstruct }

enum ReviewMode { flip, typing, typeLine, choice, lineByLine, explain }

enum ReviewGrade { fail, partial, pass }

enum ReviewRegionRole { asked, mask, cover }

/// One drawable mask on an image (ADR 0034). Geometry is in the source
/// image's own pixels or percentages of the full source, per [unit].
class ReviewRegionModel {
  const ReviewRegionModel({
    required this.role,
    required this.revealOnAnswer,
    required this.x,
    required this.y,
    required this.width,
    required this.height,
    required this.unit,
  });

  final ReviewRegionRole role;

  /// Whether local answer reveal unmasks this region; never inferred from
  /// [role] (a cover reveals on an ordinary card, never on a region card).
  final bool revealOnAnswer;
  final double x;
  final double y;
  final double width;
  final double height;
  final String unit;
}

/// The visible viewport onto a source image; region coordinates stay in
/// full-source space.
class ReviewCropModel {
  const ReviewCropModel({
    required this.x,
    required this.y,
    required this.width,
    required this.height,
    required this.unit,
  });

  final double x;
  final double y;
  final double width;
  final double height;
  final String unit;
}

class ReviewImageModel {
  const ReviewImageModel({
    required this.src,
    this.alt,
    this.regions = const [],
    this.crop,
  });

  final String src;
  final String? alt;
  final List<ReviewRegionModel> regions;
  final ReviewCropModel? crop;
}

class ReviewChecklistItemModel {
  ReviewChecklistItemModel({
    required this.checked,
    required this.text,
    required Iterable<InlineRunModel> runs,
  }) : runs = List.unmodifiable(runs);

  final bool checked;
  final String text;
  final List<InlineRunModel> runs;
}

sealed class ReviewContentUnitModel {
  const ReviewContentUnitModel();
}

/// One post-answer note and the GitHub alert badge it carries; a note alix
/// added (an augmentation, a tutor note) carries NOTE like an authored one.
class ReviewNoteModel {
  ReviewNoteModel({
    required this.badge,
    required Iterable<ReviewContentUnitModel> units,
  }) : units = List.unmodifiable(units);

  final ReviewBadge badge;
  final List<ReviewContentUnitModel> units;
}

class ReviewSentenceModel extends ReviewContentUnitModel {
  ReviewSentenceModel({
    required this.text,
    required Iterable<InlineRunModel> runs,
  }) : runs = List.unmodifiable(runs);

  final String text;
  final List<InlineRunModel> runs;
}

class ReviewCodeModel extends ReviewContentUnitModel {
  ReviewCodeModel(Iterable<String> lines) : lines = List.unmodifiable(lines);

  final List<String> lines;
}

class ReviewDiagramModel extends ReviewContentUnitModel {
  ReviewDiagramModel({
    required this.src,
    required this.width,
    required this.height,
    required this.alt,
    Iterable<ReviewRegionModel> regions = const [],
    this.revealedAlt,
  }) : regions = List.unmodifiable(regions);

  /// An absolute file path: the lean core serves diagrams from disk.
  final String src;

  /// Logical pixels; the raster behind [src] is 2x.
  final int width;
  final int height;
  final String alt;

  /// Overlay regions in RASTER pixel space (the PNG's own pixels); empty on
  /// an unmasked diagram.
  final List<ReviewRegionModel> regions;

  /// Post-answer accessible text: asked labels revealed, siblings and
  /// covers still masked. Null when nothing is masked.
  final String? revealedAlt;
}

class ReviewChecklistModel extends ReviewContentUnitModel {
  ReviewChecklistModel(Iterable<ReviewChecklistItemModel> items)
    : items = List.unmodifiable(items);

  final List<ReviewChecklistItemModel> items;
}

enum ReviewCellAlign { none, left, center, right }

class ReviewTableModel extends ReviewContentUnitModel {
  ReviewTableModel({
    required Iterable<ReviewCellAlign> aligns,
    required Iterable<Iterable<InlineRunModel>> header,
    required Iterable<Iterable<Iterable<InlineRunModel>>> rows,
  }) : aligns = List.unmodifiable(aligns),
       header = _freezeRunLines(header),
       rows = List.unmodifiable([for (final row in rows) _freezeRunLines(row)]);

  final List<ReviewCellAlign> aligns;
  final List<List<InlineRunModel>> header;

  /// Every row matches the header width: the lib pads and truncates.
  final List<List<List<InlineRunModel>>> rows;
}

/// A quoted block: its own units, never a note. Increment 5 styles it.
class ReviewQuoteModel extends ReviewContentUnitModel {
  ReviewQuoteModel(Iterable<ReviewContentUnitModel> units)
    : units = List.unmodifiable(units);

  final List<ReviewContentUnitModel> units;
}

/// One step of an answer as the client walks it: a gradeable line the learner
/// must produce, or a block (a quotation run, a table) that reveals whole and
/// is never typed. Spans are half-open into `back`.
sealed class ReviewAnswerStepModel {
  const ReviewAnswerStepModel({required this.backFrom, required this.backTo});

  final int backFrom;
  final int backTo;
}

class ReviewAnswerLineModel extends ReviewAnswerStepModel {
  const ReviewAnswerLineModel({required super.backFrom, required super.backTo});
}

class ReviewAnswerQuoteModel extends ReviewAnswerStepModel {
  ReviewAnswerQuoteModel({
    required super.backFrom,
    required super.backTo,
    required Iterable<ReviewContentUnitModel> units,
  }) : units = List.unmodifiable(units);

  final List<ReviewContentUnitModel> units;
}

class ReviewAnswerTableModel extends ReviewAnswerStepModel {
  ReviewAnswerTableModel({
    required super.backFrom,
    required super.backTo,
    required Iterable<ReviewContentUnitModel> units,
  }) : units = List.unmodifiable(units);

  final List<ReviewContentUnitModel> units;
}

class ReviewFrontStepModel {
  ReviewFrontStepModel({
    required this.front,
    required Iterable<InlineRunModel> frontRuns,
    Iterable<ReviewContentUnitModel>? frontUnits,
    this.rectsRevealed = false,
  }) : frontRuns = List.unmodifiable(frontRuns),
       frontUnits = frontUnits == null ? null : List.unmodifiable(frontUnits);

  final String front;
  final List<InlineRunModel> frontRuns;
  final List<ReviewContentUnitModel>? frontUnits;
  final bool rectsRevealed;
}

class ReviewExcerptLineModel {
  const ReviewExcerptLineModel({required this.number, required this.text});

  final int number;
  final String text;
}

class ReviewExcerptModel {
  ReviewExcerptModel({
    required this.path,
    required Iterable<ReviewExcerptLineModel> lines,
    required this.truncated,
    required this.prose,
  }) : lines = List.unmodifiable(lines);

  final String path;
  final List<ReviewExcerptLineModel> lines;
  final bool truncated;
  final bool prose;
}

class ReviewCitationModel {
  const ReviewCitationModel({required this.locator, this.excerpt, this.error});

  final String locator;
  final ReviewExcerptModel? excerpt;
  final String? error;
}

class ReviewCardModel {
  ReviewCardModel({
    required this.front,
    required Iterable<InlineRunModel> frontRuns,
    Iterable<ReviewContentUnitModel>? frontUnits,
    Iterable<ReviewFrontStepModel> frontSteps = const [],
    Iterable<int> holeSteps = const [],
    required Iterable<String> back,
    required Iterable<Iterable<InlineRunModel>> backRuns,
    required Iterable<ReviewContentUnitModel> backUnits,
    required Iterable<ReviewAnswerStepModel> answerSteps,
    required this.reshaped,
    required Iterable<ReviewNoteModel> note,
    Iterable<Iterable<ReviewContentUnitModel>> hints = const [],
    required Iterable<ReviewImageModel> images,
    required Iterable<ReviewImageModel> imagesBack,
    Iterable<ReviewCitationModel> citations = const [],
    Iterable<String> topic = const [],
    Iterable<Iterable<InlineRunModel>> topicRuns = const [],
    Iterable<ReviewContentUnitModel> topicUnits = const [],
  }) : frontRuns = List.unmodifiable(frontRuns),
       frontUnits = frontUnits == null ? null : List.unmodifiable(frontUnits),
       frontSteps = List.unmodifiable(frontSteps),
       holeSteps = List.unmodifiable(holeSteps),
       topic = List.unmodifiable(topic),
       topicRuns = _freezeRunLines(topicRuns),
       topicUnits = List.unmodifiable(topicUnits),
       back = List.unmodifiable(back),
       backRuns = _freezeRunLines(backRuns),
       backUnits = List.unmodifiable(backUnits),
       answerSteps = List.unmodifiable(answerSteps),
       note = List.unmodifiable(note),
       hints = List<List<ReviewContentUnitModel>>.unmodifiable([
         for (final hint in hints)
           List<ReviewContentUnitModel>.unmodifiable(hint),
       ]),
       images = List.unmodifiable(images),
       imagesBack = List.unmodifiable(imagesBack),
       citations = List.unmodifiable(citations);

  final String front;
  final List<InlineRunModel> frontRuns;
  final List<ReviewContentUnitModel>? frontUnits;

  final List<ReviewFrontStepModel> frontSteps;
  final List<int> holeSteps;

  /// A card table's title, labelling the front; empty on every other card.
  final List<String> back;
  final List<List<InlineRunModel>> backRuns;
  final List<ReviewContentUnitModel> backUnits;

  /// TWO counts, never one: reveal walks every step, typing asks only the
  /// gradeable ones.
  final List<ReviewAnswerStepModel> answerSteps;
  List<ReviewAnswerStepModel> get gradeableSteps =>
      answerSteps.whereType<ReviewAnswerLineModel>().toList(growable: false);
  final bool reshaped;
  final List<ReviewNoteModel> note;
  final List<List<ReviewContentUnitModel>> hints;
  final List<ReviewImageModel> images;
  final List<ReviewImageModel> imagesBack;
  final List<ReviewCitationModel> citations;

  /// The card's topic as served: the heading text first, then its prose.
  /// Empty when the card has no topic.
  final List<String> topic;
  final List<List<InlineRunModel>> topicRuns;
  final List<ReviewContentUnitModel> topicUnits;
  bool get hasTopic => topic.isNotEmpty;
  String get topicTitle => topic.isEmpty ? '' : topic.first;
}

int revealStepCount(ReviewCardModel card) => card.frontSteps.isNotEmpty
    ? card.frontSteps.length
    : card.answerSteps.length;

int filledFrontSteps(
  ReviewCardModel card, {
  required ReviewMode mode,
  required bool introducing,
  required bool answered,
  required int revealedLines,
}) {
  final steps = card.frontSteps.length;
  if (mode == ReviewMode.lineByLine && !introducing) {
    return revealedLines.clamp(0, steps);
  }
  return answered ? steps : 0;
}

ReviewFrontStepModel questionAt(ReviewCardModel card, int filled) {
  if (filled > 0) return card.frontSteps[filled - 1];
  return ReviewFrontStepModel(
    front: card.front,
    frontRuns: card.frontRuns,
    frontUnits: card.frontUnits,
  );
}

class ReviewChoiceFeedbackModel {
  const ReviewChoiceFeedbackModel({
    required this.chosen,
    required this.correct,
    required this.passed,
  });

  final int chosen;
  final int correct;
  final bool passed;
}

class ReviewMultiChoiceFeedbackModel {
  ReviewMultiChoiceFeedbackModel({
    required Iterable<int> chosen,
    required Iterable<int> correct,
    required this.passed,
  }) : chosen = Set.unmodifiable(chosen),
       correct = Set.unmodifiable(correct);

  final Set<int> chosen;
  final Set<int> correct;
  final bool passed;
}

class ReviewTypedResultModel {
  const ReviewTypedResultModel({
    required this.input,
    required this.expected,
    required this.passed,
  });

  final String input;
  final String expected;
  final bool passed;
}

class ReviewCheckFeedbackModel {
  ReviewCheckFeedbackModel({
    required Iterable<ReviewTypedResultModel> results,
    required this.passed,
  }) : results = List.unmodifiable(results);

  final List<ReviewTypedResultModel> results;
  final bool passed;
}

class ReviewCrumbModel {
  ReviewCrumbModel({
    required Iterable<String> regions,
    required this.current,
    required Iterable<Iterable<String>> cells,
  }) : regions = List.unmodifiable(regions),
       cells = List.unmodifiable([
         for (final row in cells) List<String>.unmodifiable(row),
       ]);

  final List<String> regions;
  final int current;
  final List<List<String>> cells;
}

class ReviewTutorCardModel {
  ReviewTutorCardModel({
    required this.id,
    required this.deckId,
    required this.subject,
    required this.front,
    required Iterable<String> back,
    this.at,
    required this.line,
  }) : back = List.unmodifiable(back);

  final String id;
  final String deckId;
  final String subject;
  final String front;
  final List<String> back;
  final String? at;
  final int line;
}

/// How the learner answers: typed, or sketched on a canvas. Resolved in the
/// lib (`review::state`), never inferred here.
enum ReviewInput { type, draw }

/// GitHub's five alert badges, the closed set that opens a note.
enum ReviewBadge { note, tip, important, warning, caution }

class ReviewStateModel {
  ReviewStateModel({
    this.card,
    required this.mode,
    required this.depth,
    this.input = ReviewInput.type,
    required this.introducing,
    this.topicFirst = false,
    Iterable<String>? choices,
    Iterable<Iterable<InlineRunModel>>? choiceRuns,
    this.choicesMultiple,
    Iterable<String>? keypoints,
    Iterable<Iterable<InlineRunModel>>? keypointRuns,
    required this.finished,
    required this.remaining,
    required this.reviews,
    required this.passed,
    required this.failed,
    required this.introduced,
    required this.partial,
    required this.canRestart,
    this.nextDueMs,
    required this.dueLeft,
    required this.newLeft,
    this.saveError,
    Iterable<String> loadWarnings = const [],
    this.label = '',
  }) : choices = choices == null ? null : List.unmodifiable(choices),
       choiceRuns = choiceRuns == null ? null : _freezeRunLines(choiceRuns),
       keypoints = keypoints == null ? null : List.unmodifiable(keypoints),
       keypointRuns = keypointRuns == null
           ? null
           : _freezeRunLines(keypointRuns),
       loadWarnings = List.unmodifiable(loadWarnings);

  final ReviewCardModel? card;
  final ReviewMode mode;
  final ReviewDepth depth;
  final ReviewInput input;
  final bool introducing;

  /// The current card is the sitting's first introduction from its topic;
  /// the lib decides that, never the client.
  final bool topicFirst;
  final List<String>? choices;
  final List<List<InlineRunModel>>? choiceRuns;
  final bool? choicesMultiple;
  final List<String>? keypoints;
  final List<List<InlineRunModel>>? keypointRuns;
  final bool finished;
  final int remaining;
  final int reviews;
  final int passed;
  final int failed;
  final int introduced;
  final int partial;
  final bool canRestart;
  final int? nextDueMs;
  final int dueLeft;
  final int newLeft;
  final String? saveError;
  final List<String> loadWarnings;
  final String label;
}

List<List<InlineRunModel>> _freezeRunLines(
  Iterable<Iterable<InlineRunModel>> lines,
) {
  return List.unmodifiable([
    for (final line in lines) List<InlineRunModel>.unmodifiable(line),
  ]);
}

/// What the cards of a sitting offer. A glyph stays for the rest of the
/// sitting once any card offered it.
class ReviewBarOffers {
  ReviewBarOffers({
    this.context = false,
    this.hints = false,
    this.source = false,
    this.notes = false,
  });

  bool context;
  bool hints;
  bool source;
  bool notes;

  void absorb(ReviewCardModel card) {
    context = context || card.hasTopic;
    hints = hints || card.hints.isNotEmpty;
    source = source || card.citations.isNotEmpty;
    notes = notes || card.note.isNotEmpty;
  }
}
