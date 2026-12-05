import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/shared/inline_models.dart';

/// Every text of a question in reading order, or null when a blank sits
/// where no text carries it (a code block).
List<List<InlineRunModel>>? questionTexts(
  List<InlineRunModel> runs,
  List<ReviewContentUnitModel>? units,
) => units == null ? [runs] : _unitTexts(units);

List<List<InlineRunModel>>? _unitTexts(Iterable<ReviewContentUnitModel> units) {
  final texts = <List<InlineRunModel>>[];
  for (final unit in units) {
    switch (unit) {
      case ReviewSentenceModel(:final runs):
        texts.add(runs);
      case ReviewCodeModel(:final lines):
        if (lines.any((line) => line.contains('⍰'))) return null;
      case ReviewDiagramModel():
        break;
      case ReviewChecklistModel(:final items):
        texts.addAll(items.map((item) => item.runs));
      case ReviewTableModel(:final header, :final rows):
        texts.addAll(header);
        texts.addAll(rows.expand((row) => row));
      case ReviewQuoteModel(:final units):
        final nested = _unitTexts(units);
        if (nested == null) return null;
        texts.addAll(nested);
    }
  }
  return texts;
}

List<List<InlineRunModel>> _answerWords(List<InlineRunModel> runs) {
  final words = <List<InlineRunModel>>[];
  var open = false;
  for (final run in runs) {
    if (!run.answer) {
      open = false;
      continue;
    }
    if (!open) words.add([]);
    words.last.add(run);
    open = true;
  }
  return words;
}

/// For every text of the card's question, the words its asked blanks hide,
/// read off the fully revealed question. Null when the two do not line up
/// blank for word.
List<List<List<InlineRunModel>>>? blankWords(ReviewCardModel card) {
  if (card.frontSteps.isEmpty) return null;
  final revealed = card.frontSteps.last;
  final asked = questionTexts(card.frontRuns, card.frontUnits);
  final filled = questionTexts(revealed.frontRuns, revealed.frontUnits);
  if (asked == null || filled == null || asked.length != filled.length) {
    return null;
  }
  final words = <List<List<InlineRunModel>>>[];
  for (final (index, text) in asked.indexed) {
    var blanks = 0;
    for (final run in text) {
      final holes = '⍰'.allMatches(run.text).length;
      if (holes > 0 && run.math != null) return null;
      blanks += holes;
    }
    final found = _answerWords(filled[index]);
    if (found.length != blanks) return null;
    words.add(found);
  }
  return words;
}
