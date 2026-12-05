import 'dart:io';

import 'package:flutter/services.dart';

Future<void> loadAppFonts() async {
  Future<ByteData> bytes(String path) async =>
      (await File(path).readAsBytes()).buffer.asByteData();
  final sans = FontLoader('IBM Plex Sans');
  for (final weight in const ['400', '500', '600', '700']) {
    sans.addFont(bytes('assets/fonts/ibm-plex-sans-$weight.ttf'));
  }
  final mono = FontLoader('IBM Plex Mono');
  for (final weight in const ['400', '600']) {
    mono.addFont(bytes('assets/fonts/ibm-plex-mono-$weight.ttf'));
  }
  final icons = FontLoader('MaterialIcons')
    ..addFont(bytes('build/unit_test_assets/fonts/MaterialIcons-Regular.otf'));
  await sans.load();
  await mono.load();
  await icons.load();
}
