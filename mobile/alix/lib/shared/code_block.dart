import 'package:flutter/material.dart';

const codeBlockFontFamily = 'IBM Plex Mono';

TextStyle codeBlockStyle(Color foreground) => TextStyle(
  fontFamily: codeBlockFontFamily,
  fontSize: 13,
  height: 1.45,
  color: foreground,
);

Widget codeBlockBox({Key? key, required Widget child}) =>
    SizedBox(key: key, width: double.infinity, child: child);
