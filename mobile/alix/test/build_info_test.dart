import 'package:alix_mobile/build_info.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('About names the commit on its own line when the build carries one', () {
    expect(
      aboutVersion(app: '1.2.3+4', core: '0.9.0', commit: 'e0615fde0123'),
      'mobile 1.2.3+4 / core 0.9.0\ncommit e0615fde0123',
    );
  });

  test('About shows only the versions when the build carries no commit', () {
    expect(
      aboutVersion(app: null, core: '0.9.0', commit: ''),
      'mobile dev / core 0.9.0',
    );
  });
}
