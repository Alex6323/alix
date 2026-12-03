
import 'package:flutter/material.dart';

import 'package:alix_mobile/theme.dart';

const _mono = 'IBM Plex Mono';

typedef SourceLineSpans = List<TextSpan>? Function(String text);

Widget sourceExcerptError(AlixTokens tokens, String message, {Key? key}) {
  return Container(
    key: key,
    width: double.infinity,
    padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
    decoration: BoxDecoration(
      border: Border.all(color: tokens.line),
      borderRadius: BorderRadius.circular(10),
    ),
    child: Text(
      message,
      style: TextStyle(
        color: tokens.dim,
        fontStyle: FontStyle.italic,
        fontSize: 13,
      ),
    ),
  );
}

Widget sourceExcerptBlock(
  AlixTokens tokens, {
  required String path,
  required List<(int, String)> lines,
  required bool truncated,
  required bool prose,
  SourceLineSpans? spansForLine,
}) {
  final body = _sourceLines(
    lines,
    truncated,
    tokens,
    TextStyle(fontFamily: _mono, fontSize: 13, color: tokens.text),
    spansForLine,
    wrap: prose,
  );
  return Container(
    decoration: BoxDecoration(
      border: Border.all(color: tokens.line),
      borderRadius: BorderRadius.circular(10),
    ),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
          child: Text(
            path,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontFamily: _mono,
              fontSize: 11,
              color: tokens.dim,
            ),
          ),
        ),
        Divider(height: 1, color: tokens.line),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          child: prose
              ? KeyedSubtree(key: const ValueKey('source-code'), child: body)
              : SingleChildScrollView(
                  key: const ValueKey('source-code'),
                  scrollDirection: Axis.horizontal,
                  child: body,
                ),
        ),
      ],
    ),
  );
}

Widget _sourceLines(
  List<(int, String)> lines,
  bool truncated,
  AlixTokens tokens,
  TextStyle codeStyle,
  SourceLineSpans? spansForLine, {
  required bool wrap,
}) {
  return Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      for (final line in lines)
        _gutterLine(
          line.$1,
          line.$2,
          tokens,
          codeStyle,
          spansForLine?.call(line.$2),
          wrap: wrap,
        ),
      if (truncated)
        Padding(
          padding: const EdgeInsets.only(top: 4),
          child: Text(
            '… excerpt truncated',
            style: TextStyle(
              color: tokens.faint,
              fontSize: 11,
              fontStyle: FontStyle.italic,
            ),
          ),
        ),
    ],
  );
}

Widget _gutterLine(
  int number,
  String text,
  AlixTokens tokens,
  TextStyle style,
  List<TextSpan>? spans, {
  required bool wrap,
}) {
  final line = spans == null
      ? Text(text, style: style, softWrap: wrap)
      : Text.rich(TextSpan(style: style, children: spans), softWrap: wrap);
  final body = wrap ? Expanded(child: line) : line;
  return Padding(
    padding: const EdgeInsets.symmetric(vertical: 1),
    child: Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SizedBox(
          width: 32,
          child: Text(
            '$number',
            style: TextStyle(
              fontFamily: _mono,
              fontSize: 12,
              color: tokens.faint,
            ),
          ),
        ),
        body,
      ],
    ),
  );
}
