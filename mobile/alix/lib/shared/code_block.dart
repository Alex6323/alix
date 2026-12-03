import 'package:flutter/material.dart';

const codeBlockFontFamily = 'IBM Plex Mono';

TextStyle codeBlockStyle(Color foreground) => TextStyle(
  fontFamily: codeBlockFontFamily,
  fontSize: 13,
  height: 1.45,
  color: foreground,
);

Widget codeBlockBox({Key? key, required Widget child}) => Container(
  key: key,
  width: double.infinity,
  padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
  decoration: BoxDecoration(
    color: Colors.black.withValues(alpha: 0.32),
    borderRadius: BorderRadius.circular(8),
  ),
  child: child,
);
