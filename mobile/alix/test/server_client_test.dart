// Pure-Dart tests for the pairing-URL parser, the version comparator, and
// HttpServerClient's wire behavior against an in-process dart:io HttpServer
// (loopback, port 0). No RustLib, no real alix server.
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/server_client.dart';

void main() {
  test('a server is named from its profile and host, whichever it reports', () {
    String? name(String? profile, String? host) =>
        ServerVersion(version: '1.0.0', profile: profile, host: host).name;
    expect(
      [
        name('rust', 'anna-laptop'),
        name(null, 'anna-laptop'),
        name('rust', null),
        name(null, null),
      ],
      ['rust@anna-laptop', 'anna-laptop', 'rust', null],
    );
  });

  group('parsePairingUrl', () {
    test('the exact printed form parses to a config', () {
      expect(
        parsePairingUrl('http://192.168.1.5:7777/?token=abcdef1234567890'),
        const ServerConfig(host: '192.168.1.5', port: 7777, token: 'abcdef1234567890'),
      );
    });

    test('leading and trailing whitespace from a clipboard paste is tolerated', () {
      expect(
        parsePairingUrl('  \n http://192.168.1.5:7777/?token=abc123 \n\t '),
        const ServerConfig(host: '192.168.1.5', port: 7777, token: 'abc123'),
      );
    });

    test('a missing token query parameter is rejected', () {
      expect(parsePairingUrl('http://192.168.1.5:7777/'), isNull);
    });

    test('an empty token value is rejected', () {
      expect(parsePairingUrl('http://192.168.1.5:7777/?token='), isNull);
    });

    test('garbage input is rejected, never throws', () {
      expect(parsePairingUrl('this is not a url'), isNull);
      expect(parsePairingUrl(''), isNull);
      expect(parsePairingUrl('   '), isNull);
      expect(parsePairingUrl('ftp://192.168.1.5:7777/?token=abc'), isNull);
      expect(parsePairingUrl('http://[::1/broken?token=abc'), isNull);
    });

    test('an https URL is accepted and its scheme is kept', () {
      expect(
        parsePairingUrl('https://192.168.1.5:7777/?token=abc123'),
        const ServerConfig(scheme: 'https', host: '192.168.1.5', port: 7777, token: 'abc123'),
      );
    });

    test('an http URL keeps scheme: http', () {
      final parsed = parsePairingUrl('http://192.168.1.5:7777/?token=abc123');
      expect(parsed?.scheme, 'http');
    });

    test('a missing port defaults to 80', () {
      expect(
        parsePairingUrl('http://alix.local/?token=abc123'),
        const ServerConfig(host: 'alix.local', port: 80, token: 'abc123'),
      );
    });

    test('an https URL without a port defaults to 443', () {
      expect(
        parsePairingUrl('https://alix.local/?token=abc123'),
        const ServerConfig(
          scheme: 'https',
          host: 'alix.local',
          port: 443,
          token: 'abc123',
        ),
      );
    });

    test('a bracketed IPv6 host survives', () {
      expect(
        parsePairingUrl('http://[::1]:7777/?token=abc123'),
        const ServerConfig(host: '::1', port: 7777, token: 'abc123'),
      );
    });
  });

  group('compareVersions', () {
    test('equal versions compare as zero', () {
      expect(compareVersions('0.6.0', '0.6.0'), 0);
    });

    test('a greater patch wins', () {
      expect(compareVersions('0.6.1', '0.6.0'), greaterThan(0));
      expect(compareVersions('0.6.0', '0.6.1'), lessThan(0));
    });

    test('a greater minor wins', () {
      expect(compareVersions('0.7.0', '0.6.9'), greaterThan(0));
    });

    test('a greater major wins', () {
      expect(compareVersions('1.0.0', '0.99.99'), greaterThan(0));
    });

    test('missing parts count as zero', () {
      expect(compareVersions('0.6', '0.6.0'), 0);
    });

    test('a pre-release or build suffix is ignored', () {
      expect(compareVersions('0.6.0-rc1', '0.6.0'), 0);
      expect(compareVersions('0.6.0+build5', '0.6.0'), 0);
    });

    test('comparison is numeric, not lexicographic', () {
      expect(compareVersions('10.0.0', '9.9.9'), greaterThan(0));
    });
  });

  group('remote tutor wire models', () {
    test('TutorCardContext sends both stable ids', () {
      const card = TutorCardContext(
        deckId: 'deck-d1',
        cardId: 'card-q1',
        subject: 'sample.md',
        front: 'q',
        back: ['a'],
      );

      expect(card.toJson(), {
        'deck_id': 'deck-d1',
        'card_id': 'card-q1',
        'subject': 'sample.md',
        'front': 'q',
        'back': ['a'],
        'at': null,
      });
    });

    test('RemoteAsk reads card_only and defaults an absent field to false', () {
      expect(RemoteAsk.fromJson(const {'thinking': false}).cardOnly, isFalse);
      expect(
        RemoteAsk.fromJson(const {'thinking': false, 'card_only': true}).cardOnly,
        isTrue,
      );
    });

    test('RemoteAsk reads the done snapshot: units, status, and no note', () {
      final snapshot = File('../../tests/contracts/RemoteAskDto.done.json');
      final dto = RemoteAsk.fromJson(
        jsonDecode(snapshot.readAsStringSync()) as Map<String, dynamic>,
      );

      expect(dto.thinking, isFalse);
      expect(dto.answer, 'so drops are deterministic');
      expect(dto.status, 'The tutor has partial context.');
      expect(dto.note, isNull, reason: 'an absent note is not a note result');
      expect(dto.draft?.front, 'Why does Rust use one owner per value?');
      final unit = dto.units.single as ReviewSentenceModel;
      expect(unit.text, 'so drops are deterministic');
      expect(unit.runs.single.text, 'so drops are deterministic');
    });

    test('every ContentUnitDto kind maps to its review model', () {
      const json = [
        {
          'kind': 'sentence',
          'text': 'bold x',
          'runs': [
            {'text': 'bold', 'bold': true},
            {'text': ' '},
            {
              'text': 'x',
              'math': {'display': false, 'svg': '<svg/>'},
            },
          ],
        },
        {
          'kind': 'code',
          'lines': ['fn main() {}', '  let x = 1;'],
        },
        {
          'kind': 'diagram',
          'src': '/img/0c6d4b01aba232a4',
          'width': 188,
          'height': 114,
          'alt': 'flowchart LR\n A-->B',
        },
        {
          'kind': 'checklist',
          'items': [
            {
              'checked': true,
              'text': 'done',
              'runs': [
                {'text': 'done'},
              ],
            },
            {
              'checked': false,
              'text': 'open',
              'runs': [
                {'text': 'open', 'italic': true},
              ],
            },
          ],
        },
        {
          'kind': 'table',
          'aligns': ['none', 'left', 'center', 'right'],
          'header': [
            [
              {'text': 'a'},
            ],
            [
              {'text': 'b'},
            ],
            [
              {'text': 'c'},
            ],
            [
              {'text': 'd'},
            ],
          ],
          'rows': [
            [
              [
                {'text': '1'},
              ],
              [
                {'text': '2', 'code': true},
              ],
              [
                {'text': '3'},
              ],
              [
                {'text': '4'},
              ],
            ],
          ],
        },
        {
          'kind': 'quote',
          'units': [
            {
              'kind': 'sentence',
              'text': 'quoted',
              'runs': [
                {'text': 'quoted'},
              ],
            },
          ],
        },
        {'kind': 'unknown-kind', 'text': 'dropped'},
      ];

      final units = contentUnitsFromJson(json);

      expect(units, hasLength(6), reason: 'an unknown kind is dropped');
      final sentence = units[0] as ReviewSentenceModel;
      expect(sentence.text, 'bold x');
      expect(sentence.runs[0].bold, isTrue);
      expect(sentence.runs[1].bold, isFalse);
      expect(sentence.runs[2].math?.svg, '<svg/>');
      expect(sentence.runs[2].math?.display, isFalse);
      expect((units[1] as ReviewCodeModel).lines, ['fn main() {}', '  let x = 1;']);
      final diagram = units[2] as ReviewSentenceModel;
      expect(diagram.text, 'flowchart LR\n A-->B',
          reason: 'a diagram shows its accessible text, the phone reads rasters from disk');
      final checklist = units[3] as ReviewChecklistModel;
      expect(checklist.items.map((item) => item.checked), [true, false]);
      expect(checklist.items[1].runs.single.italic, isTrue);
      final table = units[4] as ReviewTableModel;
      expect(table.aligns, [
        ReviewCellAlign.none,
        ReviewCellAlign.left,
        ReviewCellAlign.center,
        ReviewCellAlign.right,
      ]);
      expect(table.header.map((cell) => cell.single.text), ['a', 'b', 'c', 'd']);
      expect(table.rows.single[1].single.code, isTrue);
      final quote = units[5] as ReviewQuoteModel;
      expect((quote.units.single as ReviewSentenceModel).text, 'quoted');
    });
  });

  group('HttpServerClient', () {
    HttpServer? server;

    Future<HttpServer> startServer(Future<void> Function(HttpRequest request) handle) async {
      final s = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      server = s;
      s.listen((request) => handle(request));
      return s;
    }

    Future<void> respondJson(HttpRequest request, int status, Object body) async {
      request.response.statusCode = status;
      request.response.headers.contentType = ContentType.json;
      request.response.write(jsonEncode(body));
      await request.response.close();
    }

    Future<Map<String, dynamic>> readJsonBody(HttpRequest request) async {
      final text = await utf8.decoder.bind(request).join();
      return jsonDecode(text) as Map<String, dynamic>;
    }

    tearDown(() async {
      await server?.close(force: true);
      server = null;
    });

    test('the Bearer header is sent on version() and on a tutor POST', () async {
      final seen = <String>[];
      final s = await startServer((request) async {
        seen.add(request.headers.value(HttpHeaders.authorizationHeader) ?? '');
        await request.drain<void>();
        await respondJson(request, 200, {'version': '0.6.0'});
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'secret-tok'));
      addTearDown(client.close);

      expect((await client.version())?.version, '0.6.0');
      expect(
        await client.postAsk(
          const TutorCardContext(
            deckId: 'deck-d1',
            cardId: 'card-q1',
            subject: 's',
            front: 'f',
            back: ['b'],
          ),
          const [],
          'why?',
        ),
        isTrue,
      );

      expect(seen, ['Bearer secret-tok', 'Bearer secret-tok']);
    });

    test('postCard tells a kept card, a refusal, and a lost reply apart', () async {
      var call = 0;
      final bodies = <Map<String, dynamic>>[];
      final s = await startServer((request) async {
        bodies.add(await readJsonBody(request));
        call++;
        if (call == 1) {
          await respondJson(request, 200, {'id': 'card-k', 'block': '## f\nb\n<!-- id: card-k -->\n'});
        } else if (call == 2) {
          request.response.statusCode = 422;
          await request.response.close();
        } else {
          (await request.response.detachSocket()).destroy();
        }
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 't'));
      addTearDown(client.close);

      final kept = await client.postCard('deck-d1', 'card-d1', 'f', ['b']);
      expect(kept, isA<AddCardMinted>().having((r) => r.card.id, 'id', 'card-k'), reason: '200');
      final refused = await client.postCard('deck-d1', 'card-d1', 'f', ['b']);
      expect(refused, isA<AddCardRefused>().having((r) => r.status, 'status', 422), reason: '422');
      final lost = await client.postCard('deck-d1', 'card-d1', 'f', ['b']);
      expect(lost, isA<AddCardNoAnswer>(), reason: 'the reply never arrived');
      expect(
        bodies.first,
        {
          'deck_id': 'deck-d1',
          'card_id': 'card-d1',
          'front': 'f',
          'back': ['b'],
        },
        reason: 'the body names the card the draft was made on',
      );
    });

    test('a dead port reads as null within about 3.5s, no exception thrown', () async {
      final probe = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
      final deadPort = probe.port;
      await probe.close();

      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: deadPort, token: 'x'));
      addTearDown(client.close);

      final stopwatch = Stopwatch()..start();
      final version = await client.version();
      stopwatch.stop();

      expect(version, isNull);
      expect(stopwatch.elapsed, lessThan(const Duration(milliseconds: 3500)));
    });

    test('a 401 response throws PairingExpired', () async {
      final s = await startServer((request) async {
        await request.drain<void>();
        request.response.statusCode = 401;
        await request.response.close();
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'stale'));
      addTearDown(client.close);

      expect(client.version(), throwsA(isA<PairingExpired>()));
    });

    test('a version body with extra unknown fields still parses', () async {
      final s = await startServer((request) async {
        await request.drain<void>();
        await respondJson(request, 200, {
          'version': '0.6.0',
          'surprise': 42,
          'nested': {'a': 1},
        });
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);

      expect((await client.version())?.version, '0.6.0');
    });

    test('version() reads root_id when the wire sends it', () async {
      final s = await startServer((request) async {
        await request.drain<void>();
        await respondJson(request, 200, {
          'version': '0.8.0',
          'root_id': 'root-00000000000000000000000000',
        });
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);

      final probe = await client.version();
      expect(probe, isNotNull);
      expect(probe!.rootId, 'root-00000000000000000000000000');
    });

    test('version() reads rootId as null when the wire omits root_id', () async {
      final s = await startServer((request) async {
        await request.drain<void>();
        await respondJson(request, 200, {'version': '0.5.0'});
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);

      final probe = await client.version();
      expect(probe, isNotNull);
      expect(probe!.version, '0.5.0');
      expect(probe.rootId, isNull);
    });

    test('getAsk maps a corpus-shaped RemoteAskDto, including its draft', () async {
      final corpus = jsonDecode(File('../../tests/contracts/RemoteAskDto.done.json').readAsStringSync());
      final s = await startServer((request) async {
        await request.drain<void>();
        await respondJson(request, 200, corpus);
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);

      final ask = await client.getAsk();
      expect(ask, isNotNull);
      expect(ask!.thinking, isFalse);
      expect(ask.cardOnly, isFalse);
      expect(ask.answer, 'so drops are deterministic');
      expect(ask.draft, isNotNull);
      expect(ask.draft!.front, 'Why does Rust use one owner per value?');
      expect(ask.draft!.back, ['so drops are deterministic', 'no GC needed']);
    });

    test('examStart sends cards and the phone ideas document', () async {
      String? seenPath;
      Map<String, dynamic>? seenBody;
      final s = await startServer((request) async {
        seenPath = request.uri.path;
        seenBody = await readJsonBody(request);
        await respondJson(request, 200, {'phase': 'generating', 'thinking': true});
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);
      const ideas = {
        'version': 1,
        'material': 'xxh64-0123456789abcdef',
        'topics': <Object>[],
      };

      final result = await client.examStart(
        'rust.md',
        cards: const ['card-a'],
        ideas: ideas,
      );

      expect(result?.phase, 'generating');
      expect(seenPath, '/api/remote/exam/start');
      expect(seenBody, {
        'deck': 'rust.md',
        'cards': ['card-a'],
        'ideas': ideas,
      });
    });

    group('RemoteAsk.note (three wire states)', () {
      test('a corpus body with note: null parses as null (not a note result)', () async {
        final corpus = jsonDecode(File('../../tests/contracts/RemoteAskDto.done.json').readAsStringSync());
        final s = await startServer((request) async {
          await request.drain<void>();
          await respondJson(request, 200, corpus);
        });
        final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
        addTearDown(client.close);

        final ask = await client.getAsk();
        expect(ask, isNotNull);
        expect(ask!.note, isNull);
      });

      test('note: [] parses as an empty list (a settled "nothing to save")', () async {
        final s = await startServer((request) async {
          await request.drain<void>();
          await respondJson(request, 200, {
            'answer': null,
            'draft': null,
            'elapsed': null,
            'error': null,
            'note': <String>[],
            'thinking': false,
          });
        });
        final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
        addTearDown(client.close);

        final ask = await client.getAsk();
        expect(ask, isNotNull);
        expect(ask!.note, isNotNull);
        expect(ask.note, isEmpty);
      });

      test('a corpus body with note lines parses as those lines', () async {
        final corpus = jsonDecode(File('../../tests/contracts/RemoteAskDto.note.json').readAsStringSync());
        final s = await startServer((request) async {
          await request.drain<void>();
          await respondJson(request, 200, corpus);
        });
        final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
        addTearDown(client.close);

        final ask = await client.getAsk();
        expect(ask, isNotNull);
        expect(ask!.note, ['ownership drops values deterministically', 'no GC needed']);
      });
    });

    test('postNote sends card+history to /api/remote/ask/note and returns true on 2xx', () async {
      String? seenMethod;
      String? seenPath;
      Map<String, dynamic>? seenBody;
      final s = await startServer((request) async {
        seenMethod = request.method;
        seenPath = request.uri.path;
        seenBody = await readJsonBody(request);
        await respondJson(request, 200, {
          'thinking': false,
          'answer': null,
          'draft': null,
          'note': null,
          'error': null,
          'elapsed': null,
        });
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);

      final result = await client.postNote(
        const TutorCardContext(
          deckId: 'deck-d1',
          cardId: 'card-q1',
          subject: 's',
          front: 'f',
          back: ['b'],
        ),
        const [TutorTurn(q: 'q1', a: 'a1')],
      );

      expect(result, isTrue);
      expect(seenMethod, 'POST');
      expect(seenPath, '/api/remote/ask/note');
      expect(seenBody?['card'], {
        'deck_id': 'deck-d1',
        'card_id': 'card-q1',
        'subject': 's',
        'front': 'f',
        'back': ['b'],
        'at': null,
      });
      expect(seenBody?['history'], [
        {'q': 'q1', 'a': 'a1'},
      ]);
    });

    test('generateGet parses the done, generating, and error corpus phases', () async {
      final done = jsonDecode(File('../../tests/contracts/RemoteGenerateDto.done.json').readAsStringSync());
      final generating =
          jsonDecode(File('../../tests/contracts/RemoteGenerateDto.generating.json').readAsStringSync());
      final error =
          jsonDecode(File('../../tests/contracts/RemoteGenerateDto.error.json').readAsStringSync());

      Future<RemoteGenerate?> fetch(Object corpus) async {
        final s = await startServer((request) async {
          await request.drain<void>();
          await respondJson(request, 200, corpus);
        });
        final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
        final result = await client.generateGet();
        client.close();
        await s.close(force: true);
        return result;
      }

      final doneResult = await fetch(done);
      expect(doneResult, isNotNull);
      expect(doneResult!.phase, 'done');
      expect(doneResult.deck, contains('link: https://example.org'));
      expect(doneResult.filename, 'example-org.md');
      expect(doneResult.cards, 1);

      final generatingResult = await fetch(generating);
      expect(generatingResult, isNotNull);
      expect(generatingResult!.phase, 'generating');
      expect(generatingResult.deck, isNull);
      expect(generatingResult.elapsed, 4);

      final errorResult = await fetch(error);
      expect(errorResult, isNotNull);
      expect(errorResult!.phase, 'error');
      expect(errorResult.deck, isNull);
      expect(errorResult.error, 'the model returned no deck content');
    });

    test('generateStart sends url to /api/remote/generate and omits guidance when empty', () async {
      String? seenPath;
      Map<String, dynamic>? seenBody;
      final s = await startServer((request) async {
        seenPath = request.uri.path;
        seenBody = await readJsonBody(request);
        await respondJson(request, 200, {'phase': 'generating'});
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);

      final result = await client.generateStart('https://example.org', guidance: '  ');

      expect(result, isTrue);
      expect(seenPath, '/api/remote/generate');
      expect(seenBody, {'url': 'https://example.org'});
      expect(seenBody?.containsKey('guidance'), isFalse);
    });

    test('generateStart sends a trimmed non-empty guidance', () async {
      Map<String, dynamic>? seenBody;
      final s = await startServer((request) async {
        seenBody = await readJsonBody(request);
        await respondJson(request, 200, {'phase': 'generating'});
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);

      final result = await client.generateStart('https://example.org', guidance: ' focus on lifetimes ');

      expect(result, isTrue);
      expect(seenBody, {'url': 'https://example.org', 'guidance': 'focus on lifetimes'});
    });

    test('generateClose posts to /api/remote/generate/close', () async {
      String? seenMethod;
      String? seenPath;
      final s = await startServer((request) async {
        seenMethod = request.method;
        seenPath = request.uri.path;
        await request.drain<void>();
        await respondJson(request, 200, const {});
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);

      await client.generateClose();

      expect(seenMethod, 'POST');
      expect(seenPath, '/api/remote/generate/close');
    });

    test('a 401 throws PairingExpired for postNote, generateStart, and generateGet', () async {
      final s = await startServer((request) async {
        await request.drain<void>();
        request.response.statusCode = 401;
        await request.response.close();
      });
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'stale'));
      addTearDown(client.close);

      expect(
        client.postNote(
          const TutorCardContext(
            deckId: 'deck-d1',
            cardId: 'card-q1',
            subject: 's',
            front: 'f',
            back: ['b'],
          ),
          const [],
        ),
        throwsA(isA<PairingExpired>()),
      );
      expect(client.generateStart('https://example.org'), throwsA(isA<PairingExpired>()));
      expect(client.generateGet(), throwsA(isA<PairingExpired>()));
    });

    test('a dead port reads as null/false for postNote, generateStart, and generateGet, never throws',
        () async {
      final probe = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
      final deadPort = probe.port;
      await probe.close();

      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: deadPort, token: 'x'));
      addTearDown(client.close);

      expect(
        await client.postNote(
          const TutorCardContext(
            deckId: 'deck-d1',
            cardId: 'card-q1',
            subject: 's',
            front: 'f',
            back: ['b'],
          ),
          const [],
        ),
        isFalse,
      );
      expect(await client.generateStart('https://example.org'), isFalse);
      expect(await client.generateGet(), isNull);
      // generateClose returns void; the assertion is that it completes without throwing.
      await client.generateClose();
    });
  });

  group('HttpServerClient exam desks', () {
    HttpServer? server;

    Future<HttpServer> startServer(Future<void> Function(HttpRequest request) handle) async {
      final s = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      server = s;
      s.listen((request) => handle(request));
      return s;
    }

    Future<void> respondRaw(HttpRequest request, int status, String body) async {
      request.response.statusCode = status;
      request.response.headers.contentType = ContentType.json;
      request.response.add(utf8.encode(body));
      await request.response.close();
    }

    Future<HttpServerClient> clientFor(HttpServer s) async {
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: s.port, token: 'x'));
      addTearDown(client.close);
      return client;
    }

    String contract(String name) => File('../../tests/contracts/$name.json').readAsStringSync();

    tearDown(() async {
      await server?.close(force: true);
      server = null;
    });

    const gradeRequest = '{"deck":"rust.md","sitting":"s1","answers":["a"]}';
    const remediationRequest = '{"deck":"rust.md","sitting":"s1","topics":[0]}';

    final rows = <({
      String name,
      Future<Object?> Function(ServerClient client) call,
      String method,
      String path,
      Map<String, String> query,
      String? body,
      String reply,
    })>[
      (
        name: 'examStart',
        call: (client) => client.examStart('rust.md', cards: const ['card-a'], ideas: const {'version': 1}),
        method: 'POST',
        path: '/api/remote/exam/start',
        query: const {},
        body: '{"deck":"rust.md","cards":["card-a"],"ideas":{"version":1}}',
        reply: '{"phase":"generating"}',
      ),
      (
        name: 'examGet',
        call: (client) => client.examGet(),
        method: 'GET',
        path: '/api/remote/exam',
        query: const {},
        body: null,
        reply: '{"phase":"idle"}',
      ),
      (
        name: 'examCarried',
        call: (client) => client.examCarried('s1'),
        method: 'GET',
        path: '/api/remote/exam/carried',
        query: const {'sitting': 's1'},
        body: null,
        reply: '{"exam":{}}',
      ),
      (
        name: 'examClose',
        call: (client) => client.examClose('s1'),
        method: 'POST',
        path: '/api/remote/exam/close',
        query: const {},
        body: '{"sitting":"s1"}',
        reply: '',
      ),
      (
        name: 'gradingSubmit',
        call: (client) => client.gradingSubmit(gradeRequest),
        method: 'POST',
        path: '/api/remote/exam/grading',
        query: const {},
        body: gradeRequest,
        reply: '{"phase":"grading"}',
      ),
      (
        name: 'gradingRemediate',
        call: (client) => client.gradingRemediate(remediationRequest),
        method: 'POST',
        path: '/api/remote/exam/grading/remediate',
        query: const {},
        body: remediationRequest,
        reply: '{"phase":"remediating"}',
      ),
      (
        name: 'gradingGet',
        call: (client) => client.gradingGet(),
        method: 'GET',
        path: '/api/remote/exam/grading',
        query: const {},
        body: null,
        reply: '{"phase":"idle"}',
      ),
      (
        name: 'gradingClose',
        call: (client) => client.gradingClose('s1'),
        method: 'POST',
        path: '/api/remote/exam/grading/close',
        query: const {},
        body: '{"sitting":"s1"}',
        reply: '',
      ),
    ];

    test('each exam call uses its method, path, query and body', () async {
      for (final row in rows) {
        String? method;
        String? path;
        Map<String, String>? query;
        String? body;
        final s = await startServer((request) async {
          method = request.method;
          path = request.uri.path;
          query = request.uri.queryParameters;
          body = await utf8.decoder.bind(request).join();
          await respondRaw(request, 200, row.reply);
        });
        final client = await clientFor(s);

        await row.call(client);

        expect(method, row.method, reason: '${row.name} method');
        expect(path, row.path, reason: '${row.name} path');
        expect(query, row.query, reason: '${row.name} query');
        expect(body, row.body ?? '', reason: '${row.name} body');
        await s.close(force: true);
      }
    });

    test('a 401 throws PairingExpired from every exam call', () async {
      final s = await startServer((request) async {
        await request.drain<void>();
        await respondRaw(request, 401, '');
      });
      final client = await clientFor(s);

      for (final row in rows) {
        await expectLater(
          row.call(client),
          throwsA(isA<PairingExpired>()),
          reason: '${row.name} answered 401',
        );
      }
    });

    test('a grading request is sent byte for byte as given', () async {
      const requests = [
        '{"answers":["\u0001 \u20ac"],  "sitting" : "s1"}',
        '{ "answers" : ["\\u00e9 \\n \u20ac"],\n"sitting":"s1" }',
      ];
      final received = <List<int>>[];
      final types = <String?>[];
      final s = await startServer((httpRequest) async {
        received.add(await httpRequest.fold<List<int>>([], (all, chunk) => [...all, ...chunk]));
        types.add(httpRequest.headers.contentType?.mimeType);
        await respondRaw(httpRequest, 200, '{"phase":"grading"}');
      });
      final client = await clientFor(s);

      for (final (index, request) in requests.indexed) {
        received.clear();
        types.clear();

        await client.gradingSubmit(request);
        await client.gradingRemediate(request);

        expect(received.length, 2, reason: 'requests the server saw for request $index');
        expect(received[0], utf8.encode(request), reason: 'gradingSubmit bytes on the wire for request $index');
        expect(received[1], utf8.encode(request), reason: 'gradingRemediate bytes on the wire for request $index');
        expect(types, ['application/json', 'application/json'], reason: 'content types for request $index');
      }
    });

    test('a grading call maps 200, 400, 409, a dropped connection and 401', () async {
      const replyText = '{ "phase" : "results",\n "sitting":"sé€" , "thinking":false }';
      var status = 200;
      var drop = false;
      var reply = replyText;
      final s = await startServer((request) async {
        await request.drain<void>();
        if (drop) {
          final socket = await request.response.detachSocket();
          socket.destroy();
          return;
        }
        await respondRaw(request, status, reply);
      });
      final client = await clientFor(s);

      final answered = await client.gradingSubmit(gradeRequest);
      expect(answered, isA<GradingAnswered>(), reason: 'gradingSubmit answered 200');
      answered as GradingAnswered;
      expect(answered.body, replyText, reason: '200 body as received, whitespace and non-ASCII kept');
      expect(answered.state.phase, 'results', reason: '200 state phase');
      expect(answered.state.sitting, 'sé€', reason: '200 state sitting');
      expect(answered.state.thinking, isFalse, reason: '200 state thinking');

      for (final refused in [400, 404, 409, 500, 503]) {
        status = refused;
        final call = await client.gradingSubmit(gradeRequest);
        expect(call, isA<GradingRefused>(), reason: 'gradingSubmit answered $refused');
        expect((call as GradingRefused).status, refused, reason: 'status carried for $refused');
        final remediate = await client.gradingRemediate(remediationRequest);
        expect(remediate, isA<GradingRefused>(), reason: 'gradingRemediate answered $refused');
        final poll = await client.gradingGet();
        expect(poll, isA<GradingRefused>(), reason: 'gradingGet answered $refused');
      }

      status = 200;
      for (final garbage in ['[1]', 'not json', '', '"text"']) {
        reply = garbage;
        final call = await client.gradingSubmit(gradeRequest);
        expect(call, isA<GradingNoAnswer>(), reason: 'gradingSubmit answered 200 with body "$garbage"');
      }

      drop = true;
      expect(await client.gradingSubmit(gradeRequest), isA<GradingNoAnswer>(), reason: 'gradingSubmit, connection dropped');
      expect(await client.gradingGet(), isA<GradingNoAnswer>(), reason: 'gradingGet, connection dropped');

      drop = false;
      status = 401;
      await expectLater(
        client.gradingSubmit(gradeRequest),
        throwsA(isA<PairingExpired>()),
        reason: 'gradingSubmit answered 401',
      );
    });

    test('a 200 reply without a string phase and a bool thinking is no answer', () async {
      const bodies = {
        'empty object': '{}',
        'phase of another type': '{"phase":5,"thinking":false}',
        'phase missing': '{"thinking":false}',
        'thinking missing': '{"phase":"idle"}',
        'thinking of another type': '{"phase":"idle","thinking":"no"}',
      };
      for (final MapEntry(key: row, value: reply) in bodies.entries) {
        final s = await startServer((request) async {
          await request.drain<void>();
          await respondRaw(request, 200, reply);
        });
        final client = await clientFor(s);

        expect(await client.gradingSubmit(gradeRequest), isA<GradingNoAnswer>(), reason: 'gradingSubmit, row $row: $reply');
        expect(await client.gradingRemediate(remediationRequest), isA<GradingNoAnswer>(), reason: 'gradingRemediate, row $row: $reply');
        expect(await client.gradingGet(), isA<GradingNoAnswer>(), reason: 'gradingGet, row $row: $reply');
        expect(await client.examGet(), isNull, reason: 'examGet, row $row: $reply');
        expect(await client.examStart('rust.md'), isNull, reason: 'examStart, row $row: $reply');
        await s.close(force: true);
      }
    });

    test('a workspace deadline posts name and date and maps each reply', () async {
      for (final (date, status, expected) in [
        ('2027-01-01', 200, DeadlineCall.saved),
        (null, 200, DeadlineCall.saved),
        ('2027-01-01', 400, DeadlineCall.refused),
        ('2027-01-01', 500, DeadlineCall.refused),
        ('2027-01-01', 401, DeadlineCall.expired),
      ]) {
        String? path;
        Object? body;
        final s = await startServer((request) async {
          path = request.uri.path;
          body = jsonDecode(await utf8.decoder.bind(request).join());
          await respondRaw(request, status, '{"decks":[]}');
        });
        final client = await clientFor(s);

        final call = await client.setWorkspaceDeadline('ws', date);

        expect(call, expected, reason: 'date $date, status $status');
        expect(path, '/api/workspace/deadline', reason: 'date $date, status $status');
        expect(body, {'name': 'ws', 'date': date}, reason: 'date $date is sent as an explicit key');
        await s.close(force: true);
      }
    });

    test('a workspace deadline with no server listening is unreachable', () async {
      final s = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      final port = s.port;
      await s.close(force: true);
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: port, token: 'x'));
      addTearDown(client.close);

      expect(await client.setWorkspaceDeadline('ws', '2027-01-01'), DeadlineCall.unreachable);
    });

    test('a grading call with no server listening is no answer', () async {
      final s = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      final port = s.port;
      await s.close(force: true);
      final client = HttpServerClient(ServerConfig(host: '127.0.0.1', port: port, token: 'x'));
      addTearDown(client.close);

      expect(await client.gradingSubmit(gradeRequest), isA<GradingNoAnswer>(), reason: 'gradingSubmit, port closed');
      expect(await client.gradingClose('s1'), isFalse, reason: 'gradingClose, port closed');
    });

    test('the grading reply states read from the pinned replies', () async {
      for (final (name, phase, thinking) in [
        ('GradingReply.idle', 'idle', false),
        ('GradingReply.grading', 'grading', true),
        ('GradingReply.results', 'results', false),
        ('GradingReply.remediated', 'remediated', false),
      ]) {
        final text = contract(name);
        final s = await startServer((request) async {
          await request.drain<void>();
          await respondRaw(request, 200, text);
        });
        final client = await clientFor(s);

        final call = await client.gradingGet();

        expect(call, isA<GradingAnswered>(), reason: '$name answered');
        call as GradingAnswered;
        expect(call.body, text, reason: '$name body as received');
        expect(call.state.phase, phase, reason: '$name phase');
        expect(call.state.thinking, thinking, reason: '$name thinking');
        await s.close(force: true);
      }
    });

    test('the carried body is returned verbatim and a 404 is null', () async {
      final carried = contract('CarriedReplyDto');
      var status = 200;
      var body = carried;
      String? seenSitting;
      final s = await startServer((request) async {
        seenSitting = request.uri.queryParameters['sitting'];
        await request.drain<void>();
        await respondRaw(request, status, body);
      });
      final client = await clientFor(s);

      expect(await client.examCarried('s 1&x=é/#'), carried, reason: 'carried body as received on 200');
      expect(seenSitting, 's 1&x=é/#', reason: 'sitting the server decoded from the query');

      body = '{ "exam" :  {}, \n "questions_units":[] }';
      expect(await client.examCarried('s1'), body, reason: 'carried body with odd whitespace on 200');

      for (final other in [400, 404, 409, 500, 503]) {
        status = other;
        expect(await client.examCarried('s1'), isNull, reason: 'carried answered $other');
      }

      status = 401;
      await expectLater(client.examCarried('s1'), throwsA(isA<PairingExpired>()), reason: 'carried answered 401');
    });

    test('a close is true on 200 and false on another status', () async {
      var status = 200;
      final s = await startServer((request) async {
        await request.drain<void>();
        await respondRaw(request, status, '');
      });
      final client = await clientFor(s);

      expect(await client.examClose('s1'), isTrue, reason: 'examClose answered 200');
      expect(await client.gradingClose('s1'), isTrue, reason: 'gradingClose answered 200');
      for (final other in [400, 500]) {
        status = other;
        expect(await client.examClose('s1'), isFalse, reason: 'examClose answered $other');
        expect(await client.gradingClose('s1'), isFalse, reason: 'gradingClose answered $other');
      }
    });

    test('the generation reply reads the ready phase', () async {
      for (final (name, phase, sitting, unknown, thinking) in [
        ('RemoteExamDto.idle', 'idle', null, <String>[], false),
        ('RemoteExamDto.generating', 'generating', '0123456789abcdefghjkmnpqrs', ['card-gone'], true),
        ('RemoteExamDto.ready', 'ready', '0123456789abcdefghjkmnpqrs', <String>[], false),
      ]) {
        final text = contract(name);
        final s = await startServer((request) async {
          await request.drain<void>();
          await respondRaw(request, 200, text);
        });
        final client = await clientFor(s);

        final polled = await client.examGet();
        final started = await client.examStart('rust.md');

        for (final (call, exam) in [('examGet', polled), ('examStart', started)]) {
          expect(exam, isNotNull, reason: '$name through $call');
          expect(exam!.phase, phase, reason: '$name phase through $call');
          expect(exam.sitting, sitting, reason: '$name sitting through $call');
          expect(exam.unknownCards, unknown, reason: '$name unknownCards through $call');
          expect(exam.thinking, thinking, reason: '$name thinking through $call');
          expect(exam.deck, name.endsWith('idle') ? '' : 'rust.md', reason: '$name deck through $call');
        }
        await s.close(force: true);
      }
    });

    test('the generating reply carries elapsed and estimate, and a 409 start is null', () async {
      var status = 200;
      final text = contract('RemoteExamDto.generating');
      final s = await startServer((request) async {
        await request.drain<void>();
        await respondRaw(request, status, text);
      });
      final client = await clientFor(s);

      final exam = await client.examGet();
      expect(exam?.elapsed, 12, reason: 'generating elapsed');
      expect(exam?.estimate, 'usually 10 to 20 minutes', reason: 'generating estimate');
      expect(exam?.error, isNull, reason: 'generating error');

      status = 409;
      expect(await client.examStart('rust.md'), isNull, reason: 'examStart answered 409');
    });
  });

  group('HttpServerClient.uriFor', () {
    test('dials through the pairing\'s scheme, http and https alike', () {
      for (final scheme in ['http', 'https']) {
        final client = HttpServerClient(
          ServerConfig(scheme: scheme, host: 'desk.local', port: 7777, token: 'x'),
        );
        final uri = client.uriFor('/api/version');
        expect(uri.scheme, scheme, reason: '$scheme pairing');
        expect(uri.host, 'desk.local');
        expect(uri.port, 7777);
        expect(uri.path, '/api/version');
      }
    });
  });
}
