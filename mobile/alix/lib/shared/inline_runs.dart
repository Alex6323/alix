import 'dart:math' show max;

import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';

import 'package:alix_mobile/shared/blank_pill.dart';
import 'package:alix_mobile/shared/code_block.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';

const _mono = codeBlockFontFamily;

final _codeToken = RegExp(r'[^\p{L}\p{M}\p{N}_\s]+', unicode: true);
final _space = RegExp(r'\s', unicode: true);

typedef AskedHoleSpanBuilder = InlineSpan Function(TextStyle style);

List<String> codeSegments(String code) {
  final segments = <String>[];
  var start = 0;
  for (final token in _codeToken.allMatches(code)) {
    if (token.end == code.length || _space.hasMatch(code[token.end])) continue;
    segments.add(code.substring(start, token.end));
    start = token.end;
  }
  segments.add(code.substring(start));
  return segments;
}

/// The width of one line of the text below it. An [InlineRuns] that sets
/// `wholeCode` uses it to keep a code span that fits on a line unbroken and
/// to show a longer one as a block.
class CodeLineWidth extends InheritedWidget {
  const CodeLineWidth({super.key, required this.width, required super.child});

  final double width;

  static double? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<CodeLineWidth>()?.width;

  static Widget narrowed({required double by, required Widget child}) {
    return Builder(
      builder: (context) {
        final outer = maybeOf(context);
        if (outer == null) return child;
        return CodeLineWidth(width: outer - by, child: child);
      },
    );
  }

  @override
  bool updateShouldNotify(CodeLineWidth oldWidget) => oldWidget.width != width;
}

bool hasHoleMarker(String text) => InlineRuns._holeMarker.hasMatch(text);

class InlineCodeBlock extends StatelessWidget {
  const InlineCodeBlock({
    super.key,
    required this.code,
    required this.foreground,
  });

  final String code;
  final Color foreground;

  @override
  Widget build(BuildContext context) =>
      codeBlockBox(child: Text(code, style: codeBlockStyle(foreground)));
}

class InlineRuns extends StatelessWidget {
  const InlineRuns({
    super.key,
    required this.runs,
    required this.style,
    this.textAlign = TextAlign.start,
    this.contextHoles = false,
    this.blankColor,
    this.mutedBlankColor,
    this.askedHoleSpanBuilder,
    this.maxLines,
    this.wholeCode = false,
    this.codeFontSize,
    this.codeFontWeight,
    this.blankWords,
  });

  final List<InlineRunModel> runs;
  final TextStyle style;
  final TextAlign textAlign;
  final bool contextHoles;
  final Color? blankColor;
  final Color? mutedBlankColor;
  final AskedHoleSpanBuilder? askedHoleSpanBuilder;
  final int? maxLines;
  final bool wholeCode;
  final double? codeFontSize;
  final FontWeight? codeFontWeight;

  /// The word of every asked blank of these runs, in reading order. With
  /// it a blank takes the room of its word, shown or not.
  final List<List<InlineRunModel>>? blankWords;

  @override
  Widget build(BuildContext context) {
    final codeColor = Theme.of(context).alix.code;
    final blocks = <Widget>[];
    var inline = <InlineRunModel>[];

    final lineWidth = wholeCode ? CodeLineWidth.maybeOf(context) : null;
    final keepWhole = lineWidth != null;
    final scaler = MediaQuery.textScalerOf(context);
    final words = blankWords;
    final blankLine = words == null ? null : CodeLineWidth.maybeOf(context);
    final blanks = words == null || blankLine == null
        ? null
        : _WordBlanks(
            words,
            blankLine,
            scaler,
            DefaultTextStyle.of(context).style,
          );

    void flushInline() {
      if (inline.isEmpty) return;
      blocks.add(
        _inlineText(inline, codeColor, keepWhole: keepWhole, blanks: blanks),
      );
      inline = <InlineRunModel>[];
    }

    var afterBlock = false;
    for (final run in runs) {
      if (run.math?.display ?? false) {
        flushInline();
        blocks.add(_displayMath(run));
        afterBlock = false;
      } else if (lineWidth != null &&
          _isWholeCode(run) &&
          _codeWidth(run, codeColor, scaler) > lineWidth) {
        if (inline.isNotEmpty && _isPlainText(inline.last)) {
          final last = inline.removeLast();
          final trimmed = last.text.trimRight();
          if (trimmed.isNotEmpty) inline.add(_withText(last, trimmed));
        }
        flushInline();
        blocks.add(
          InlineCodeBlock(code: run.text, foreground: codeColor),
        );
        afterBlock = true;
      } else if (afterBlock && _isPlainText(run)) {
        final trimmed = run.text.trimLeft();
        if (trimmed.isNotEmpty) inline.add(_withText(run, trimmed));
        afterBlock = false;
      } else {
        inline.add(run);
        afterBlock = false;
      }
    }
    flushInline();

    if (blocks.isEmpty) return const SizedBox.shrink();
    if (blocks.length == 1) return blocks.single;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: _crossAxisAlignment(textAlign),
      children: [
        for (final (index, block) in blocks.indexed) ...[
          if (index > 0) const SizedBox(height: 8),
          block,
        ],
      ],
    );
  }

  bool _isPlainText(InlineRunModel run) =>
      !run.code && run.math == null && !run.sub && !run.sup;

  bool _isWholeCode(InlineRunModel run) =>
      run.code &&
      run.math == null &&
      !run.sub &&
      !run.sup &&
      !(contextHoles && _holeMarker.hasMatch(run.text));

  double _codeWidth(InlineRunModel run, Color codeColor, TextScaler scaler) {
    final painter = TextPainter(
      text: TextSpan(text: run.text, style: _runStyle(run, codeColor)),
      textDirection: TextDirection.ltr,
      textScaler: scaler,
      maxLines: 1,
    )..layout();
    final width = painter.width;
    painter.dispose();
    return width;
  }

  InlineRunModel _withText(InlineRunModel run, String text) => InlineRunModel(
    text: text,
    bold: run.bold,
    italic: run.italic,
    strike: run.strike,
    code: run.code,
    link: run.link,
    ins: run.ins,
    answer: run.answer,
  );

  Widget _inlineText(
    List<InlineRunModel> inline,
    Color codeColor, {
    required bool keepWhole,
    _WordBlanks? blanks,
  }) {
    final standaloneMath = inline.length == 1 && inline.single.math != null;
    final spans = <InlineSpan>[];
    for (var index = 0; index < inline.length; index++) {
      var end = index + 1;
      if (blanks != null && inline[index].answer) {
        while (end < inline.length && inline[end].answer) {
          end++;
        }
        final filled = _wordBlank(blanks, codeColor, shown: true);
        if (filled != null) {
          spans.add(filled);
          index = end - 1;
          continue;
        }
      }
      for (final run in inline.sublist(index, end)) {
        spans.addAll(
          _inlineSpans(
            run,
            standaloneMath: standaloneMath,
            codeColor: codeColor,
            keepWhole: keepWhole,
            blanks: blanks,
          ),
        );
      }
      index = end - 1;
    }
    return Text.rich(
      TextSpan(style: style, children: spans),
      textAlign: textAlign,
      softWrap: true,
      maxLines: maxLines,
      overflow: maxLines == null ? null : TextOverflow.ellipsis,
    );
  }

  TextSpan _text(String text, TextStyle style) => TextSpan(
    text: text,
    style: style,
    semanticsLabel: text.contains('\u200B')
        ? text.replaceAll('\u200B', '')
        : null,
  );

  List<InlineSpan> _inlineSpans(
    InlineRunModel run, {
    required bool standaloneMath,
    required Color codeColor,
    required bool keepWhole,
    _WordBlanks? blanks,
  }) {
    final math = run.math;
    if (math != null) {
      final svg = math.svg;
      if (svg != null) {
        return [
          WidgetSpan(
            alignment: PlaceholderAlignment.baseline,
            baseline: TextBaseline.alphabetic,
            child: Semantics(
              label: run.text,
              child: ExcludeSemantics(
                child: SvgPicture.string(
                  svg,
                  height:
                      (style.fontSize ?? 14) * (standaloneMath ? 1.45 : 1.2),
                  fit: BoxFit.contain,
                  colorFilter: ColorFilter.mode(
                    style.color ?? Colors.black,
                    BlendMode.srcIn,
                  ),
                ),
              ),
            ),
          ),
        ];
      }
      return _mathErrorSpans(run);
    }
    if (run.sub || run.sup) {
      return [_scriptSpan(run, codeColor, blanks)];
    }
    final breakable = !run.code
        ? run
        : keepWhole && _isWholeCode(run)
        ? _withText(run, run.text.replaceAll(' ', '\u00A0'))
        : _withCodeBreaks(run);
    if (!contextHoles) {
      return [_text(breakable.text, _runStyle(run, codeColor))];
    }
    return _contextSpans(breakable, codeColor, blanks);
  }

  InlineRunModel _withCodeBreaks(InlineRunModel run) =>
      _withText(run, codeSegments(run.text).join('\u200B'));

  InlineSpan _scriptSpan(
    InlineRunModel run,
    Color codeColor,
    _WordBlanks? blanks,
  ) {
    final Widget text = contextHoles && _holeMarker.hasMatch(run.text)
        ? Text.rich(
            TextSpan(children: _contextSpans(run, codeColor, blanks)),
            softWrap: false,
          )
        : Text.rich(
            _text(run.text, _runStyle(run, codeColor)),
            softWrap: false,
          );
    if (run.sup) {
      return WidgetSpan(
        alignment: PlaceholderAlignment.aboveBaseline,
        baseline: TextBaseline.alphabetic,
        child: Padding(
          padding: EdgeInsets.only(bottom: (style.fontSize ?? 14) * 0.28),
          child: text,
        ),
      );
    }
    return WidgetSpan(
      alignment: PlaceholderAlignment.belowBaseline,
      baseline: TextBaseline.alphabetic,
      child: text,
    );
  }

  static final _holeMarker = RegExp('⍰|⬚');

  /// The next asked blank at the width of its word, or null when its word
  /// is unknown, is not plain text, or does not fit on a line.
  InlineSpan? _wordBlank(
    _WordBlanks blanks,
    Color codeColor, {
    required bool shown,
  }) {
    final word = blanks.next();
    if (word == null ||
        word.isEmpty ||
        word.any((run) => run.math != null || run.sub || run.sup)) {
      return null;
    }
    final styles = [
      for (final run in word)
        _runStyle(run, codeColor).copyWith(height: BlankPill.heightEm),
    ];
    final color = blankColor ?? style.color ?? Colors.black;
    final fontSize = styles.first.fontSize ?? 14;
    double measure(InlineSpan span) {
      final painter = TextPainter(
        text: TextSpan(style: blanks.defaults, children: [span]),
        textDirection: TextDirection.ltr,
        textScaler: blanks.scaler,
        maxLines: 1,
      )..layout();
      final width = painter.width;
      painter.dispose();
      return width;
    }

    final text = TextSpan(
      children: [
        for (final (index, run) in word.indexed)
          TextSpan(text: run.text, style: styles[index]),
      ],
    );
    final width = max(
      measure(text),
      measure(TextSpan(text: 'n' * _blankMinChars, style: styles.first)),
    ).ceilToDouble();
    if (width + wordBlankPadding(blanks.scaler.scale(fontSize)) >
        blanks.lineWidth) {
      return null;
    }
    return WidgetSpan(
      alignment: PlaceholderAlignment.baseline,
      baseline: TextBaseline.alphabetic,
      child: shown
          ? FilledBlank(
              fontSize: fontSize,
              color: color,
              wordWidth: width,
              word: text,
            )
          : BlankPill(
              asked: true,
              fontSize: fontSize,
              color: color,
              wordWidth: width,
              wordLine: TextSpan(
                children: [
                  for (final style in styles)
                    TextSpan(text: '\u200B', style: style),
                ],
              ),
            ),
    );
  }

  List<InlineSpan> _contextSpans(
    InlineRunModel run,
    Color codeColor, [
    _WordBlanks? blanks,
  ]) {
    final spans = <InlineSpan>[];
    final marker = _holeMarker;
    var start = 0;
    for (final match in marker.allMatches(run.text)) {
      if (match.start > start) {
        spans.add(
          _text(
            run.text.substring(start, match.start),
            _runStyle(run, codeColor),
          ),
        );
      }
      final asked = match.group(0) == '⍰';
      final runStyle = _runStyle(run, codeColor);
      final typed = asked ? askedHoleSpanBuilder : null;
      if (typed != null) {
        blanks?.next();
        spans.add(typed(runStyle));
      } else {
        final sized = asked && blanks != null
            ? _wordBlank(blanks, codeColor, shown: false)
            : null;
        spans.add(
          sized ??
              blankPillSpan(
                asked: asked,
                fontSize: runStyle.fontSize ?? 14,
                color:
                    (asked ? blankColor : mutedBlankColor) ??
                    style.color ??
                    Colors.black,
              ),
        );
      }
      start = match.end;
    }
    if (start < run.text.length) {
      spans.add(_text(run.text.substring(start), _runStyle(run, codeColor)));
    }
    return spans;
  }

  List<InlineSpan> _mathErrorSpans(InlineRunModel run) {
    return [
      TextSpan(
        text: run.text,
        style: style.copyWith(fontFamily: _mono),
      ),
      TextSpan(
        text: '  math could not render',
        style: style.copyWith(
          fontFamily: _mono,
          fontStyle: FontStyle.italic,
          color: (style.color ?? Colors.black).withValues(alpha: 0.72),
        ),
      ),
    ];
  }

  Widget _displayMath(InlineRunModel run) {
    final svg = run.math?.svg;
    if (svg == null) {
      return Text.rich(
        TextSpan(style: style, children: _mathErrorSpans(run)),
        textAlign: textAlign,
      );
    }
    return Semantics(
      label: run.text,
      child: ExcludeSemantics(
        child: LayoutBuilder(
          builder: (context, constraints) {
            return Center(
              child: ConstrainedBox(
                constraints: BoxConstraints(maxWidth: constraints.maxWidth),
                child: FittedBox(
                  fit: BoxFit.scaleDown,
                  child: SvgPicture.string(
                    svg,
                    colorFilter: ColorFilter.mode(
                      style.color ?? Colors.black,
                      BlendMode.srcIn,
                    ),
                  ),
                ),
              ),
            );
          },
        ),
      ),
    );
  }

  TextStyle _runStyle(InlineRunModel run, Color codeColor) {
    final decorations = [
      if (run.strike) TextDecoration.lineThrough,
      if (run.link || run.ins) TextDecoration.underline,
    ];
    final scriptSize = (run.sub || run.sup)
        ? (style.fontSize ?? 14) * 0.75
        : run.code
        ? codeFontSize ?? style.fontSize
        : style.fontSize;
    return style.copyWith(
      color: run.answer && blankColor != null
          ? blankColor
          : run.code
          ? codeColor
          : style.color,
      fontFamily: run.code ? _mono : style.fontFamily,
      fontWeight: run.bold
          ? FontWeight.w700
          : run.code
          ? codeFontWeight ?? style.fontWeight
          : style.fontWeight,
      fontStyle: run.italic ? FontStyle.italic : style.fontStyle,
      fontSize: scriptSize,
      decoration: decorations.isEmpty
          ? style.decoration
          : TextDecoration.combine(decorations),
    );
  }
}

const _blankMinChars = 8;

/// The words of a text's asked blanks, handed out in reading order.
class _WordBlanks {
  _WordBlanks(this.words, this.lineWidth, this.scaler, this.defaults);

  final List<List<InlineRunModel>> words;
  final double lineWidth;
  final TextScaler scaler;
  final TextStyle defaults;
  var _next = 0;

  List<InlineRunModel>? next() {
    final index = _next++;
    return index < words.length ? words[index] : null;
  }
}

CrossAxisAlignment _crossAxisAlignment(TextAlign align) {
  return switch (align) {
    TextAlign.center => CrossAxisAlignment.center,
    TextAlign.right || TextAlign.end => CrossAxisAlignment.end,
    TextAlign.justify => CrossAxisAlignment.stretch,
    TextAlign.left || TextAlign.start => CrossAxisAlignment.start,
  };
}
