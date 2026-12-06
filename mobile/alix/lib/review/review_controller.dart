import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';

import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/review_port.dart';
import 'package:alix_mobile/review/sketch.dart';

class ReviewController extends ChangeNotifier {
  factory ReviewController({
    required ReviewPortFactory factory,
    required String deckPath,
    required String rootDir,
    ReviewDepth? depth,
    bool cram = false,
    bool skipIntroduction = false,
    String? device,
  }) {
    return ReviewController._(
      factory,
      deckPath,
      rootDir,
      depth,
      cram,
      skipIntroduction,
      device,
    );
  }

  ReviewController._(
    this._factory,
    this._deckPath,
    this._rootDir,
    this._depth,
    this._cram,
    this._skipIntroduction,
    this._device,
  ) {
    _open();
  }

  final ReviewPortFactory _factory;
  final String _deckPath;
  final String _rootDir;
  final ReviewDepth? _depth;
  final bool _cram;
  final bool _skipIntroduction;
  final String? _device;

  ReviewPort? _port;
  ReviewStateModel? _state;
  String? _readTopic;
  String? _openError;
  bool _revealed = false;
  int _revealedLines = 0;
  ReviewChoiceFeedbackModel? _choice;
  ReviewMultiChoiceFeedbackModel? _multiChoice;
  final Set<int> _multiSelected = {};
  ReviewCheckFeedbackModel? _checkFeedback;
  List<ReviewTypedResultModel> _typelineChecked = const [];
  final Set<int> _tickedKeypoints = {};
  final Sketch _sketch = Sketch();
  bool _attemptOpen = false;
  bool _serverLive = false;
  int _openedHints = 0;
  int _served = 0;

  ReviewStateModel get state {
    final state = _state;
    if (state == null) throw StateError('review session is not open');
    return state;
  }

  String? get openError => _openError;

  /// Counts the cards served; the same card served again counts again.
  int get served => _served;
  bool get revealed => _revealed;
  int get revealedLines => _revealedLines;
  ReviewChoiceFeedbackModel? get choice => _choice;
  ReviewMultiChoiceFeedbackModel? get multiChoice => _multiChoice;
  Set<int> get multiSelected => Set.unmodifiable(_multiSelected);
  ReviewCheckFeedbackModel? get checkFeedback => _checkFeedback;

  /// TypeLine's accepted prefix: the gradeable steps already checked, which
  /// the next check resubmits so the server always pairs by true position.
  List<ReviewTypedResultModel> get typelineChecked =>
      List.unmodifiable(_typelineChecked);
  Set<int> get tickedKeypoints => Set.unmodifiable(_tickedKeypoints);
  Sketch get sketch => _sketch;
  bool get isDrawing => state.input == ReviewInput.draw;
  bool get attemptOpen => _attemptOpen;
  bool get serverLive => _serverLive;
  bool get cram => _cram;
  int get openedHints => _openedHints;
  ReviewTutorCardModel? get tutorCard => _requirePort().tutorCard;

  bool get hasChoices => state.choices?.isNotEmpty ?? false;
  bool get isTyping =>
      state.mode == ReviewMode.typing || state.mode == ReviewMode.typeLine;
  bool get isExplain =>
      state.mode == ReviewMode.explain &&
      !state.introducing &&
      state.keypoints != null;

  bool lineDone(ReviewCardModel card) {
    return state.mode == ReviewMode.lineByLine &&
        _revealedLines >= revealStepCount(card);
  }

  void setServerLive(bool live) {
    if (_serverLive == live) return;
    _serverLive = live;
    notifyListeners();
  }

  void install(ReviewStateModel next) {
    _install(next);
    notifyListeners();
  }

  void choose(int chosen) {
    _choice = _requirePort().choose(chosen);
    notifyListeners();
  }

  void toggleChoice(int index) {
    if (!_multiSelected.remove(index)) _multiSelected.add(index);
    notifyListeners();
  }

  void submitChoices() {
    _multiChoice = _requirePort().chooseMulti(_multiSelected.toList());
    notifyListeners();
  }

  void check(List<String> lines) {
    if (state.mode == ReviewMode.typeLine) {
      // One gradeable step at a time. The accepted prefix is resubmitted with
      // the new line so the server pairs by true position, and its reply IS
      // the whole result set, so the last one doubles as the closing feedback.
      final sent = [
        for (final result in _typelineChecked) result.input,
        ...lines,
      ];
      final feedback = _requirePort().check(sent);
      if (feedback != null) {
        _typelineChecked = feedback.results;
        final owed = state.card?.gradeableSteps.length ?? 0;
        if (_typelineChecked.length >= owed) _checkFeedback = feedback;
      }
    } else {
      _checkFeedback = _requirePort().check(lines);
    }
    notifyListeners();
  }

  bool openHint() {
    if (_openedHints > 0) return true;
    final card = state.card;
    final tutor = tutorCard;
    if (card == null || card.hints.isEmpty || tutor == null) return false;
    if (!_requirePort().openHint(tutor.id)) return false;
    _openedHints = 1;
    notifyListeners();
    return true;
  }

  void openNextHint() {
    final available = state.card?.hints.length ?? 0;
    if (_openedHints == 0 || _openedHints >= available) return;
    _openedHints++;
    notifyListeners();
  }

  void openAttempt() {
    _attemptOpen = true;
    notifyListeners();
  }

  void toggleKeypoint(int index) {
    if (!_tickedKeypoints.remove(index)) _tickedKeypoints.add(index);
    notifyListeners();
  }

  void reveal() {
    _revealed = true;
    notifyListeners();
  }

  void selectSketchTool(SketchTool tool) {
    _sketch.selectTool(tool);
    notifyListeners();
  }

  void sketchBegin(Offset point, PointerDeviceKind kind) {
    _sketch.begin(point, kind);
    notifyListeners();
  }

  void sketchExtend(Offset point) {
    _sketch.extend(point);
    notifyListeners();
  }

  void sketchEnd() {
    _sketch.end();
    notifyListeners();
  }

  void sketchUndo() {
    _sketch.undo();
    notifyListeners();
  }

  void sketchClear() {
    _sketch.clear();
    notifyListeners();
  }

  void revealNextLine() {
    _revealedLines++;
    notifyListeners();
  }

  void restart() {
    _open();
    notifyListeners();
  }

  void introduce() => install(_requirePort().introduce());

  void skip() => install(_requirePort().skip());

  ReviewBarOffers get offers => _requirePort().offers();

  void grade(ReviewGrade grade) => install(_requirePort().grade(grade));

  ReviewGrade get verdictGrade => _requirePort().keypointGrade(
    covered: _tickedKeypoints.length,
    total: state.keypoints?.length ?? 0,
  );

  ReviewCrumbModel? crumb(int nowMs) => _requirePort().crumb(nowMs);

  String mintTutorCard({required String front, required List<String> back}) {
    return _requirePort().mintTutorCard(front: front, back: back);
  }

  String recordMintedCard({required String block}) {
    return _requirePort().recordMintedCard(block: block);
  }

  void applyCardNote({required String id, required List<String> notes}) {
    _requirePort().applyCardNote(id: id, notes: notes);
    _state = _requirePort().state;
    notifyListeners();
  }

  /// The current card's topic is met for the first time and its page has
  /// not been passed.
  bool get topicToRead {
    final card = state.card;
    return card != null &&
        state.topicFirst &&
        card.hasTopic &&
        _readTopic != card.topic.join('\n');
  }

  void readTopic() {
    _readTopic = state.card?.topic.join('\n');
    notifyListeners();
  }

  ReviewPort _requirePort() {
    final port = _port;
    if (port == null) throw StateError('review session is not open');
    return port;
  }

  void _open() {
    try {
      final port = _factory.open(
        deckPath: _deckPath,
        rootDir: _rootDir,
        depth: _depth,
        cram: _cram,
        skipIntroduction: _skipIntroduction,
        device: _device,
      );
      _port = port;
      _openError = null;
      _readTopic = null;
      _install(port.state);
    } on ReviewOpenFailure catch (error) {
      _port = null;
      _state = null;
      _openError = error.message;
    }
  }

  void _install(ReviewStateModel next) {
    _state = next;
    _served++;
    _revealed = false;
    _revealedLines = 0;
    _choice = null;
    _multiChoice = null;
    _multiSelected.clear();
    _checkFeedback = null;
    _typelineChecked = const [];
    _tickedKeypoints.clear();
    _sketch.reset();
    _attemptOpen = false;
    _openedHints = 0;
  }
}
