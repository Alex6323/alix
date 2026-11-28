const String kAlixCommit = String.fromEnvironment('ALIX_COMMIT');

String aboutVersion({
  required String? app,
  required String core,
  String commit = kAlixCommit,
}) {
  final versions = 'mobile ${app ?? 'dev'} / core $core';
  return commit.isEmpty ? versions : '$versions\ncommit $commit';
}
