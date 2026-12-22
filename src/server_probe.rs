use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::Duration,
};

const PROBE_WINDOW: Duration = Duration::from_millis(300);
const MAX_ANSWER_BYTES: u64 = 4096;

pub fn is_running(port: u16, profile: &str) -> bool {
    health_answer(port).is_some_and(|answer| names_profile(&answer, profile))
}

pub fn running_flags(profiles: &[(u16, &str)]) -> Vec<bool> {
    std::thread::scope(|scope| {
        let probes: Vec<_> = profiles
            .iter()
            .map(|&(port, profile)| scope.spawn(move || is_running(port, profile)))
            .collect();
        probes
            .into_iter()
            .map(|probe| probe.join().unwrap_or(false))
            .collect()
    })
}

fn health_answer(port: u16) -> Option<Vec<u8>> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, PROBE_WINDOW).ok()?;
    stream.set_read_timeout(Some(PROBE_WINDOW)).ok()?;
    stream.set_write_timeout(Some(PROBE_WINDOW)).ok()?;
    write!(
        stream,
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut answer = Vec::new();
    stream
        .take(MAX_ANSWER_BYTES)
        .read_to_end(&mut answer)
        .ok()?;
    Some(answer)
}

fn names_profile(answer: &[u8], profile: &str) -> bool {
    let Some(head_end) = answer.windows(4).position(|window| window == b"\r\n\r\n") else {
        return false;
    };
    let (head, body) = answer.split_at(head_end);
    head.starts_with(b"HTTP/1.1 200 ")
        && serde_json::from_slice::<serde_json::Value>(&body[4..])
            .is_ok_and(|value| value == serde_json::json!({"app": "alix", "profile": profile}))
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{Arc, Condvar, Mutex},
        thread::JoinHandle,
    };

    use super::*;

    fn reply(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn read_request_head(stream: &TcpStream) -> String {
        let mut reader = BufReader::new(stream);
        let mut head = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                return head;
            }
            head.push_str(&line);
        }
    }

    fn answer_once(reply: String) -> (u16, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request_head(&stream);
            let _ = stream.write_all(reply.as_bytes());
            request
        });
        (port, server)
    }

    fn probe_against(reply: String, profile: &str) -> (bool, String) {
        let (port, server) = answer_once(reply);
        let running = is_running(port, profile);
        (running, server.join().unwrap())
    }

    #[test]
    fn the_probe_is_true_only_for_this_profiles_health() {
        let rows = [
            ("200 OK", r#"{"app":"alix","profile":"main"}"#, true),
            (
                "503 Service Unavailable",
                r#"{"app":"alix","profile":"main"}"#,
                false,
            ),
            ("200 OK", r#"{"app":"alix","profile":"other"}"#, false),
            ("200 OK", r#"{"app":"else","profile":"main"}"#, false),
            (
                "200 OK",
                r#"{"app":"alix","profile":"main","version":"1"}"#,
                false,
            ),
            ("200 OK", r#"{"app":"alix","#, false),
            ("200 OK", "hello", false),
            ("404 Not Found", r#"{"app":"alix","profile":"main"}"#, false),
        ];
        for (status, body, expected) in rows {
            let (running, _) = probe_against(reply(status, body), "main");
            assert_eq!(expected, running, "status {status} body {body}");
        }

        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        assert!(!is_running(port, "main"), "a refused connection on {port}");
    }

    #[test]
    fn the_probe_calls_a_503_not_running() {
        let (running, _) = probe_against(
            reply(
                "503 Service Unavailable",
                r#"{"app":"alix","profile":"main"}"#,
            ),
            "main",
        );
        assert!(!running);
    }

    #[test]
    fn the_probe_sends_no_token() {
        let (_, request) = probe_against(
            reply("200 OK", r#"{"app":"alix","profile":"main"}"#),
            "main",
        );

        assert!(request.starts_with("GET /health HTTP/1.1\r\n"), "{request}");
        let lowered = request.to_ascii_lowercase();
        assert!(!lowered.contains("authorization"), "{request}");
        assert!(!lowered.contains("token"), "{request}");
    }

    #[test]
    fn a_listener_that_stays_silent_past_the_window_is_not_running() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_request_head(&stream);
            let _ = released.recv_timeout(Duration::from_secs(10));
            let _ =
                stream.write_all(reply("200 OK", r#"{"app":"alix","profile":"main"}"#).as_bytes());
        });

        let running = is_running(port, "main");

        let _ = release.send(());
        server.join().unwrap();
        assert!(!running, "an answer that came only after the probe gave up");
    }

    struct AcceptCount {
        accepted: Mutex<usize>,
        changed: Condvar,
    }

    impl AcceptCount {
        fn accept_and_wait_for(&self, total: usize) {
            let mut accepted = self.accepted.lock().unwrap();
            *accepted += 1;
            self.changed.notify_all();
            let _ = self
                .changed
                .wait_timeout_while(accepted, Duration::from_secs(10), |accepted| {
                    *accepted < total
                })
                .unwrap();
        }
    }

    #[test]
    fn probes_run_side_by_side_not_one_after_another() {
        const PROFILES: usize = 3;
        let count = Arc::new(AcceptCount {
            accepted: Mutex::new(0),
            changed: Condvar::new(),
        });
        let mut ports = Vec::new();
        let mut servers = Vec::new();
        for _ in 0..PROFILES {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            ports.push(listener.local_addr().unwrap().port());
            let count = Arc::clone(&count);
            servers.push(std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                read_request_head(&stream);
                count.accept_and_wait_for(PROFILES);
                let _ = stream
                    .write_all(reply("200 OK", r#"{"app":"alix","profile":"main"}"#).as_bytes());
            }));
        }
        let profiles: Vec<(u16, &str)> = ports.iter().map(|&port| (port, "main")).collect();

        let flags = running_flags(&profiles);

        for server in servers {
            server.join().unwrap();
        }
        assert_eq!(
            vec![true; PROFILES],
            flags,
            "each listener answers only once every probe has connected"
        );
    }
}
