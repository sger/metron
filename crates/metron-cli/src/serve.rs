//! `metron serve`: the metrics over HTTP, for Prometheus on the same Mac.
//!
//! Just enough HTTP/1.1 for `GET /metrics`, one connection at a time. Two
//! things keep it private: it only listens on loopback addresses, and it only
//! answers requests addressed to one. Without the second, a web page could
//! point a name of its own at 127.0.0.1 (DNS rebinding) and read the answer.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Args;
use metron_sampler::{Extras, Sampler, Snapshot};

use crate::metrics;

/// Asked again sooner than this, it answers with the same figures.
const MIN_INTERVAL: Duration = Duration::from_secs(1);
/// A client gets this long to send its request, and to take the answer.
const PATIENCE: Duration = Duration::from_secs(1);
const MAX_REQUEST: usize = 8 * 1024;

#[derive(Args)]
pub struct ServeArgs {
    /// Address and port to listen on. Only loopback addresses are allowed.
    #[arg(long, value_name = "ADDRESS", default_value = "127.0.0.1:9470")]
    listen: SocketAddr,
    /// Don't read frequency, residency, power, temperature or memory (IOReport).
    #[arg(long)]
    no_power: bool,
}

pub fn run(args: &ServeArgs) -> Result<()> {
    let listener = listen(args.listen)?;
    let mut sampler = if args.no_power {
        Sampler::without_power()
    } else {
        Sampler::new()
    }
    .context("starting sampler")?;
    sampler.set_extras(Extras::ALL);
    // The first figures need something to cover.
    thread::sleep(MIN_INTERVAL);
    eprintln!(
        "Metrics for this Mac only: http://{}/metrics. Ctrl-C stops.",
        listener.local_addr()?
    );

    let mut exporter = Exporter::new(|| Ok(sampler.tick()?));
    loop {
        // One client that goes away must not end it.
        let served = listener
            .accept()
            .and_then(|(stream, _)| serve(stream, &mut exporter));
        if let Err(e) = served
            && !matches!(
                e.kind(),
                io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::WouldBlock
                    | io::ErrorKind::TimedOut
            )
        {
            eprintln!("metron serve: {e}");
            // Out of file descriptors, for example: don't spin.
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn listen(address: SocketAddr) -> Result<TcpListener> {
    if !address.ip().is_loopback() {
        bail!(
            "{} can be reached from other computers; metron only listens on loopback addresses \
             such as 127.0.0.1 or [::1]",
            address.ip()
        );
    }
    TcpListener::bind(address).with_context(|| format!("listening on {address}"))
}

/// Samples when asked, and keeps the page for [`MIN_INTERVAL`].
struct Exporter<F> {
    tick: F,
    last: Option<(Instant, String)>,
}

impl<F: FnMut() -> Result<Snapshot>> Exporter<F> {
    fn new(tick: F) -> Self {
        Self { tick, last: None }
    }

    fn page(&mut self, now: Instant) -> Result<String> {
        if let Some((taken, page)) = &self.last
            && now.duration_since(*taken) < MIN_INTERVAL
        {
            return Ok(page.clone());
        }
        let snapshot = (self.tick)()?;
        let page = metrics::page(
            env!("CARGO_PKG_VERSION"),
            &snapshot,
            metron_sampler::thermal_state(),
        );
        self.last = Some((now, page.clone()));
        Ok(page)
    }
}

fn serve(
    mut stream: TcpStream,
    exporter: &mut Exporter<impl FnMut() -> Result<Snapshot>>,
) -> io::Result<()> {
    stream.set_write_timeout(Some(PATIENCE))?;
    let Some(request) = read_request(&mut stream)? else {
        return Ok(()); // not HTTP, or gave up: nothing to answer
    };
    let answer = answer(&request, || exporter.page(Instant::now()));
    stream.write_all(&answer.to_bytes())
}

/// Everything up to the empty line, or `None` when it doesn't come.
fn read_request(stream: &mut TcpStream) -> io::Result<Option<Vec<u8>>> {
    let deadline = Instant::now() + PATIENCE;
    let mut request = Vec::new();
    let mut chunk = [0; 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || request.len() > MAX_REQUEST {
            return Ok(None);
        }
        stream.set_read_timeout(Some(left))?;
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(None);
        }
        request.extend_from_slice(&chunk[..read]);
        if request.windows(4).any(|w| w == b"\r\n\r\n") {
            return Ok(Some(request));
        }
    }
}

#[derive(Debug, PartialEq)]
struct Answer {
    status: &'static str,
    content_type: &'static str,
    body: String,
    /// The body's length is announced but the body not sent (`HEAD`).
    head: bool,
}

impl Answer {
    fn text(status: &'static str, body: &str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            body: format!("{body}\n"),
            head: false,
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let allow = if self.status.starts_with("405") {
            "Allow: GET, HEAD\r\n"
        } else {
            ""
        };
        format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{allow}\
             Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
             Connection: close\r\n\r\n{}",
            self.status,
            self.content_type,
            self.body.len(),
            if self.head { "" } else { &self.body }
        )
        .into_bytes()
    }
}

/// `page` is only called for a request that may have it.
fn answer(request: &[u8], page: impl FnOnce() -> Result<String>) -> Answer {
    let bad = || Answer::text("400 Bad Request", "That isn't an HTTP/1.1 request.");
    let Ok(request) = std::str::from_utf8(request) else {
        return bad();
    };
    let mut lines = request.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return bad();
    };
    if !version.starts_with("HTTP/1.") {
        return bad();
    }
    let mut hosts = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, host)| host.trim());
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return bad();
    };
    if !is_local(host) {
        return Answer::text(
            "403 Forbidden",
            "Metron only answers requests to localhost or a loopback address.",
        );
    }

    let head = method == "HEAD";
    let answer = if method != "GET" && !head {
        Answer::text("405 Method Not Allowed", "Metron is read-only.")
    } else if target.split('?').next() != Some("/metrics") {
        Answer::text("404 Not Found", "The metrics are at /metrics.")
    } else {
        match page() {
            Ok(body) => Answer {
                status: "200 OK",
                content_type: metrics::CONTENT_TYPE,
                body,
                head,
            },
            Err(e) => Answer::text(
                "503 Service Unavailable",
                &format!("Can't read this Mac: {e:#}"),
            ),
        }
    };
    Answer { head, ..answer }
}

/// Whether a `Host` header names this Mac's loopback, on any port (an SSH
/// tunnel may use another one).
fn is_local(host: &str) -> bool {
    let (name, port) = match host.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((name, "")) => (name, None),
            Some((name, rest)) => match rest.strip_prefix(':') {
                Some(port) => (name, Some(port)),
                None => return false,
            },
            None => return false,
        },
        None => host
            .split_once(':')
            .map_or((host, None), |(name, port)| (name, Some(port))),
    };
    port.is_none_or(|p| p.parse::<u16>().is_ok())
        && (name.eq_ignore_ascii_case("localhost")
            || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()))
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;

    use super::*;
    use crate::testing::{QOS, recorded};

    fn ask(request: &str) -> Answer {
        answer(request.as_bytes(), || Ok("figures\n".to_owned()))
    }

    fn get(target: &str, host: &str) -> Answer {
        ask(&format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n"))
    }

    #[test]
    fn only_loopback_addresses_are_listened_on() {
        for refused in ["0.0.0.0:0", "192.168.1.20:0", "[::]:0", "[fe80::1]:0"] {
            let error = listen(refused.parse().unwrap()).unwrap_err();
            assert!(error.to_string().contains("loopback"), "{refused}: {error}");
        }
        assert!(listen("127.0.0.1:0".parse().unwrap()).is_ok());
    }

    #[test]
    fn a_taken_port_is_named() {
        let taken = listen("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = taken.local_addr().unwrap();
        let error = listen(address).unwrap_err();
        assert!(error.to_string().contains(&address.to_string()));
    }

    #[test]
    fn hosts_that_are_this_mac() {
        for host in [
            "localhost",
            "LOCALHOST:9470",
            "127.0.0.1:9470",
            "127.0.0.1",
            "[::1]:9470",
            "[::1]",
            "localhost:19470",
        ] {
            assert!(is_local(host), "{host}");
        }
        for host in [
            "",
            "evil.example",
            "evil.example:9470",
            "localhost.evil.example",
            "127.0.0.1.evil.example",
            "192.168.1.20:9470",
            "localhost:evil",
            "[::1]evil",
            "[::1",
            "::1",
            "user@localhost",
        ] {
            assert!(!is_local(host), "{host}");
        }
    }

    #[test]
    fn metrics_are_served_at_one_path() {
        let ok = get("/metrics", "localhost:9470");
        assert_eq!((ok.status, ok.body.as_str()), ("200 OK", "figures\n"));
        assert_eq!(ok.content_type, metrics::CONTENT_TYPE);
        assert_eq!(get("/metrics?x=1", "localhost").status, "200 OK");
        assert!(get("/", "localhost").status.starts_with("404"));
        assert!(get("/metrics/..", "localhost").status.starts_with("404"));
    }

    /// The figures aren't even read for a request that may not have them.
    #[test]
    fn strangers_and_nonsense_are_turned_away() {
        let turned_away = |request: &str, status: &str| {
            let answer = answer(request.as_bytes(), || panic!("read for {request:?}"));
            assert!(answer.status.starts_with(status), "{request:?}: {answer:?}");
        };
        turned_away("GET /metrics HTTP/1.1\r\nHost: evil.example\r\n\r\n", "403");
        turned_away("GET /metrics HTTP/1.1\r\n\r\n", "400");
        turned_away(
            "GET /metrics HTTP/1.1\r\nHost: localhost\r\nHost: evil.example\r\n\r\n",
            "400",
        );
        turned_away("POST /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n", "405");
        turned_away("GET /metrics\r\n\r\n", "400");
        turned_away("\r\n\r\n", "400");
    }

    #[test]
    fn head_announces_the_body_without_sending_it() {
        let head = ask("HEAD /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let bytes = String::from_utf8(head.to_bytes()).unwrap();
        assert!(bytes.contains("Content-Length: 8\r\n") && bytes.ends_with("\r\n\r\n"));
    }

    #[test]
    fn a_failed_sample_is_an_error_not_an_empty_page() {
        let request = b"GET /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let failed = answer(request, || Err(anyhow!("no luck")));
        assert!(failed.status.starts_with("503") && failed.body.contains("no luck"));
    }

    #[test]
    fn samples_at_most_once_a_second() {
        let (snapshot, _) = recorded(QOS, None);
        let mut ticks = 0;
        let mut exporter = Exporter::new(|| {
            ticks += 1;
            if ticks == 2 {
                bail!("no luck");
            }
            Ok(snapshot.clone())
        });
        let start = Instant::now();
        let first = exporter.page(start).unwrap();
        let again = exporter.page(start + Duration::from_millis(999)).unwrap();
        assert_eq!(first, again);
        // An error isn't kept.
        let later = start + MIN_INTERVAL;
        assert!(exporter.page(later).is_err());
        assert!(exporter.page(later).is_ok());
        assert_eq!(ticks, 3);
    }

    #[test]
    fn over_a_real_connection() {
        let (snapshot, _) = recorded(QOS, None);
        let listener = listen("127.0.0.1:0".parse().unwrap()).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        // In two pieces, as a network may deliver it.
        client.write_all(b"GET /metrics HTTP/1.1\r\nHo").unwrap();
        client.write_all(b"st: localhost\r\n\r\n").unwrap();
        let mut exporter = Exporter::new(|| Ok(snapshot.clone()));
        serve(listener.accept().unwrap().0, &mut exporter).unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(headers.contains(&format!("Content-Length: {}\r\n", body.len())));
        assert!(body.contains("metron_tier_usage_ratio{tier=\"Super\"}"));
    }
}
