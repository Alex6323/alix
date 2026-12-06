import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';

import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/walk/walk_models.dart';
import 'package:alix_mobile/walk/walk_port.dart';

class WalkController extends ChangeNotifier {
  factory WalkController({
    required WalkPortFactory factory,
    required String deckPath,
    required String rootDir,
    String? device,
    bool cram = false,
  }) {
    return WalkController._(
      () => factory.open(
        deckPath: deckPath,
        rootDir: rootDir,
        device: device,
        cram: cram,
      ),
    );
  }

  factory WalkController.tutorial({
    required WalkPortFactory factory,
    required String baseDir,
    String? device,
  }) {
    return WalkController._(
      () => factory.openTutorial(baseDir: baseDir, device: device),
    );
  }

  WalkController._(this._opener) {
    _open();
  }

  final WalkPort Function() _opener;

  WalkPort? _port;
  WalkStateModel? _state;
  String? _openError;
  ReviewChoiceFeedbackModel? _choice;
  ReviewMultiChoiceFeedbackModel? _multiChoice;
  final Set<int> _multiSelected = {};
  final Sketch _sketch = Sketch();
  bool _serverLive = false;
  int _revealedLines = 0;
  int _openedHints = 0;
  int _served = 0;
  String? _readTopic;

  WalkStateModel get state {
    final state = _state;
    if (state == null) throw StateError('walk is not open');
    return state;
  }

  String? get openError => _openError;

  /// Counts the items served; the same item served again counts again.
  int get served => _served;
  ReviewChoiceFeedbackModel? get choice => _choice;
  ReviewMultiChoiceFeedbackModel? get multiChoice => _multiChoice;
  Set<int> get multiSelected => Set.unmodifiable(_multiSelected);
  Sketch get sketch => _sketch;
  bool get serverLive => _serverLive;
  bool get isTutorial => _port?.isTutorial ?? false;
  bool get hasChoices => state.choices?.isNotEmpty ?? false;
  bool get revealed => state.phase == WalkPhase.answer && !hasChoices;
  int get revealedLines => _revealedLines;
  int get openedHints => _openedHints;
  ReviewTutorCardModel? get tutorCard => _requirePort().tutorCard;

  void setServerLive(bool live) {
    if (_serverLive == live) return;
    _serverLive = live;
    notifyListeners();
  }

  void choose(int chosen) {
    final port = _requirePort();
    _choice = port.choose(chosen);
    _state = port.state;
    notifyListeners();
  }

  void toggleChoice(int index) {
    if (!_multiSelected.remove(index)) _multiSelected.add(index);
    notifyListeners();
  }

  void submitChoices() {
    final port = _requirePort();
    _multiChoice = port.chooseMulti(_multiSelected.toList());
    _state = port.state;
    notifyListeners();
  }

  void reveal() {
    _state = _requirePort().reveal();
    notifyListeners();
  }

  void revealNextLine() {
    final card = state.card;
    _revealedLines++;
    if (card == null || _revealedLines >= revealStepCount(card)) {
      reveal();
      return;
    }
    notifyListeners();
  }

  void grade(ReviewGrade grade) {
    _install(_requirePort().grade(grade));
    notifyListeners();
  }

  /// False on the walk's last remaining item: there is nowhere to move it.
  bool get canSkip => state.position + 1 < state.total;

  void skip() {
    _install(_requirePort().skip());
    notifyListeners();
  }

  ReviewBarOffers get offers => _requirePort().offers();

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

  void nextWalk() {
    _readTopic = null;
    _install(_requirePort().restart());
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

  String mintTutorCard({required String front, required List<String> back}) {
    return _requirePort().mintTutorCard(front: front, back: back);
  }

  String recordMintedCard({required String block}) {
    return _requirePort().recordMintedCard(block: block);
  }

  void applyCardNote({required String id, required List<String> notes}) {
    final port = _requirePort();
    port.applyCardNote(id: id, notes: notes);
    _state = port.state;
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

  WalkPort _requirePort() {
    final port = _port;
    if (port == null) throw StateError('walk is not open');
    return port;
  }

  void _open() {
    try {
      final port = _opener();
      _port = port;
      _openError = null;
      _install(port.state);
    } on WalkOpenFailure catch (error) {
      _port = null;
      _state = null;
      _openError = error.message;
    }
  }

  void _install(WalkStateModel next) {
    _state = next;
    _served++;
    _choice = null;
    _multiChoice = null;
    _multiSelected.clear();
    _sketch.reset();
    _revealedLines = 0;
    _openedHints = 0;
  }
}
