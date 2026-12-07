import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

void main() {
  test('the phase-4 baseline mutation inventory is line-exact', () {
    expect(_linesContaining('lib/review_screen.dart', 'setState('), isEmpty);
    expect(
      _linesContaining(
        'lib/review/review_controller.dart',
        'notifyListeners();',
      ),
      [
        113,
        118,
        123,
        128,
        133,
        154,
        164,
        172,
        177,
        182,
        187,
        192,
        197,
        202,
        207,
        212,
        217,
        222,
        227,
        256,
        271,
      ],
      reason:
          'setServerLive, install, choose, toggleChoice, submitChoices, '
          'check, accepted first hint, next hint, openAttempt, toggleKeypoint, '
          'reveal, '
          'the six sketch transitions (tool, begin, extend, end, undo, '
          'clear), revealNextLine, restart, applyCardNote, and readTopic own every '
          'ReviewController mutation',
    );
    expect(_linesContaining('lib/picker_screen.dart', 'setState('), isEmpty);
    expect(
      _linesContaining(
        'lib/picker/picker_controller.dart',
        'notifyListeners();',
      ),
      [84, 206],
      reason:
          'setServerReachable and _notifyIfLive own every picker mutation; '
          'listing, strip, and search transitions notify through it, and '
          'deadline and setPairedRoot transitions reload; the paired '
          'deadline added an import line above both',
    );
    expect(
      _linesContaining(
        'lib/picker/generate_controller.dart',
        'notifyListeners();',
      ),
      [62, 111, 115, 123],
      reason:
          'begin, complete, progress, and fail own every generation mutation',
    );
    expect(_linesContaining('lib/trace_screen.dart', 'setState('), isEmpty);
    expect(
      _linesContaining('lib/trace/trace_controller.dart', 'notifyListeners();'),
      [41, 46, 51],
      reason:
          'predict, grade, and restart are the three named '
          'TraceSessionController mutations',
    );
    expect(_linesContaining('lib/walk_screen.dart', 'setState('), isEmpty);
    expect(
      _linesContaining('lib/walk/walk_controller.dart', 'notifyListeners();'),
      [
        81, 88, 93, 100, 105, 115, 120, 128, 140, 148,
        154, 159, 164, 169, 174, 179, 184, 199, 214,
      ],
      reason:
          'setServerLive, choose, toggleChoice, submitChoices, reveal, '
          'revealNextLine, grade, skip, openHint, openNextHint, nextWalk, the six '
          'sketch transitions, applyCardNote, and readTopic own every WalkController '
          'mutation',
    );
    expect(
      [
        ..._sites('lib/review_screen.dart', 'ListenableBuilder('),
        ..._sites('lib/picker_screen.dart', 'ListenableBuilder('),
        ..._sites('lib/picker/generate_sheet.dart', 'ListenableBuilder('),
        ..._sites('lib/trace_screen.dart', 'ListenableBuilder('),
        ..._sites('lib/walk_screen.dart', 'ListenableBuilder('),
      ],
      [
        'lib/review_screen.dart:396',
        'lib/picker_screen.dart:1124',
        'lib/picker_screen.dart:1478',
        'lib/picker/generate_sheet.dart:42',
        'lib/trace_screen.dart:129',
        'lib/walk_screen.dart:281',
      ],
      reason:
          'sync wiring added imports, fields, and methods above build() in '
          'review_screen.dart and picker_screen.dart, the topic sheet '
          'opener became one shared Context/Hint panel in review_screen.dart, '
          'and the skip-introduction switch added a field to both, moving '
          'their single ListenableBuilder site; the tutor conversation '
          'ownership added an import, four fields, and three methods to '
          'review_screen.dart; the walk launch added an import and a method '
          'to picker_screen.dart; the session-end conflict check added '
          'imports, a field, and methods to trace_screen.dart; the shared '
          'showTopicSheet shortened the opener in review_screen.dart and '
          'walk_screen.dart by four lines; the review menu'"'"'s skip added a '
          'method to review_screen.dart; retirement moved into '
          'TutorConversation.retire, shortening both screens; the walk hint '
          'sheet added an import line and a method to walk_screen.dart; '
          'the tutorial entry added a constructor and the opener choice to '
          'walk_screen.dart and replaced the copy with a push in '
          'picker_screen.dart; prepared-exam polling and resume added fields '
          'and methods above picker_screen.dart build(), and the exam screen '
          'took over closing its client, removing a line above it; '
          'per-topic remediation passes the topic id to the bridge, adding '
          'a line above picker_screen.dart build(); '
          'the kept exam sitting start added a top-level slot, its '
          'sitting-id lookup, refusal and recorded outcome, and its '
          'reuse above '
          'picker_screen.dart build(); '
          'the remediation refusal for an unkept sitting added a line above '
          'it; '
          'the launch sheet rebuilds from the remote exam slot and the exam '
          'notice through a second site (840), and moving exam '
          'generation into the sheet added the start and cancel methods '
          'above build(); '
          'an unanswered exam poll keeping the last slot added a line above '
          'it; '
          'the exam notice added a field and lines above both sites; '
          'an unanswered poll keeping the timer added lines above both; '
          'the cram walk widened _openWalk above both and added a field to '
          'walk_screen.dart; a successful cancel clearing the notice added a '
          'line above both; '
          "the held exam's hand-off, discard and opening added fields and "
          'methods above both; '
          'the exam routines checking that the picker is still mounted '
          'added lines above both; '
          'the paired deadline added two methods above the second site; '
          'the bottom bar added the workspace sheet above both; the last '
          'row replaced the continue opener and its stored deck, removing '
          'lines above both; the sync notice added a method and listener '
          'lines above both; '
          'the review bottom bar added imports, fields and sheet openers '
          'above build() in review_screen.dart and walk_screen.dart; '
          'the topic page replaced the self-opening sheet, removing its '
          'opener above build() in both; '
          'the server probe reading any answer as live removed a line above '
          'every site in review_screen.dart, picker_screen.dart and '
          'walk_screen.dart; '
          'generate_sheet.dart is unchanged',
    );
  });

  test('the phase-4 baseline has two timers and no stream subscriptions', () {
    final paths = [
      'lib/review_screen.dart',
      'lib/picker_screen.dart',
      'lib/picker/generate_controller.dart',
      'lib/trace_screen.dart',
    ];
    expect(
      [
        for (final path in paths) ...[
          ..._sites(path, 'Timer('),
          ..._sites(path, 'Timer.periodic('),
        ],
      ],
      ['lib/picker_screen.dart:443', 'lib/picker/generate_controller.dart:142'],
    );
    expect([
      for (final path in paths) ..._sites(path, 'StreamSubscription'),
      for (final path in paths) ..._sites(path, '.listen('),
    ], isEmpty);
  });
}

List<int> _linesContaining(String path, String needle) {
  return [
    for (final (index, line) in File(path).readAsLinesSync().indexed)
      if (line.contains(needle)) index + 1,
  ];
}

List<String> _sites(String path, String needle) {
  return [for (final line in _linesContaining(path, needle)) '$path:$line'];
}
