//! CONV-084 `--open`: the converter's tracker, a repository API with `issues` and `labels` under one address
//! (`CS_TRIAGE_URL`, such as `http://host:3000/api/v1/repos/<owner>/<repo>`, with `CS_TRIAGE_TOKEN` sent as
//! `Authorization: token`), over plain HTTP/1.1. This build has no
//! TLS, so only `http://` addresses are taken. Nothing here runs unless `--open` is given.

use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

use serde_json::{Value, json};

/// The most a tracker's answer may hold.
const MAX_ANSWER: u64 = 16 * 1024 * 1024;
/// Issues per page when listing the tracker's titles.
const PAGE: usize = 50;

/// The tracker the drafts are opened in.
pub(crate) struct Tracker {
    host: String,
    port: u16,
    /// The repository's API path, without a trailing `/`.
    path: String,
    token: Option<String>,
}

impl Tracker {
    /// The tracker `url` names, with `token`.
    pub(crate) fn new(url: &str, token: Option<String>) -> Result<Self, String> {
        let rest = url
            .strip_prefix("http://")
            .ok_or("CS_TRIAGE_URL: only an http:// address is taken (this build has no TLS)")?;
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (
                host,
                port.parse()
                    .map_err(|_| format!("CS_TRIAGE_URL: invalid port {port:?}"))?,
            ),
            None => (authority, 80),
        };
        if host.is_empty() {
            return Err("CS_TRIAGE_URL: no host".into());
        }
        Ok(Self {
            host: host.into(),
            port,
            path: format!("/{}", path.trim_end_matches('/')),
            token,
        })
    }

    /// Every issue title the tracker holds, open or closed.
    pub(crate) fn titles(&self) -> Result<Vec<String>, String> {
        let mut titles = Vec::new();
        for page in 1.. {
            let answer = self.request(
                "GET",
                &format!(
                    "{}/issues?state=all&type=issues&limit={PAGE}&page={page}",
                    self.path
                ),
                None,
            )?;
            let issues = answer
                .as_array()
                .ok_or("the tracker's issue list is not a list")?;
            titles.extend(
                issues
                    .iter()
                    .filter_map(|issue| issue["title"].as_str().map(str::to_owned)),
            );
            if issues.len() < PAGE {
                break;
            }
        }
        Ok(titles)
    }

    /// The id of the tracker's `support` label, when it has one.
    pub(crate) fn support_label(&self) -> Result<Option<i64>, String> {
        let answer = self.request("GET", &format!("{}/labels?limit=50", self.path), None)?;
        Ok(answer.as_array().and_then(|labels| {
            labels
                .iter()
                .find(|label| label["name"] == "support")
                .and_then(|label| label["id"].as_i64())
        }))
    }

    /// Opens an issue titled `title` with `body`, labelled `label` when given.
    pub(crate) fn open(&self, title: &str, body: &str, label: Option<i64>) -> Result<(), String> {
        let issue = json!({"title": title, "body": body, "labels": label.into_iter().collect::<Vec<_>>()});
        self.request("POST", &format!("{}/issues", self.path), Some(&issue))
            .map(|_| ())
    }

    fn request(&self, method: &str, target: &str, body: Option<&Value>) -> Result<Value, String> {
        let failed = |error: std::io::Error| format!("the tracker at {}:{}: {error}", self.host, self.port);
        let address = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(failed)?
            .next()
            .ok_or_else(|| format!("the tracker's host {} has no address", self.host))?;
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(10)).map_err(failed)?;
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .map_err(failed)?;
        let body = body.map(Value::to_string).unwrap_or_default();
        let mut request = format!(
            "{method} {target} HTTP/1.1\r\nHost: {}:{}\r\nUser-Agent: cs-convert-triage\r\nAccept: \
             application/json\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            self.host,
            self.port,
            body.len()
        );
        if let Some(token) = &self.token {
            request.push_str(&format!("Authorization: token {token}\r\n"));
        }
        request.push_str("\r\n");
        request.push_str(&body);
        stream.write_all(request.as_bytes()).map_err(failed)?;
        let mut answer = Vec::new();
        stream
            .take(MAX_ANSWER + 1)
            .read_to_end(&mut answer)
            .map_err(failed)?;
        if answer.len() as u64 > MAX_ANSWER {
            return Err("the tracker's answer is over 16 MB".into());
        }
        let split = answer
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or("the tracker's answer has no header end")?;
        let head = String::from_utf8_lossy(&answer[..split]);
        let mut payload = answer[split + 4..].to_vec();
        let status: u16 = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .ok_or("the tracker's answer has no status")?;
        if head
            .lines()
            .any(|line| line.to_ascii_lowercase().replace(' ', "") == "transfer-encoding:chunked")
        {
            payload = dechunk(&payload)?;
        }
        if !(200..300).contains(&status) {
            let text = String::from_utf8_lossy(&payload);
            return Err(format!(
                "the tracker answered {status} to {method} {target}: {}",
                text.chars().take(200).collect::<String>()
            ));
        }
        if payload.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&payload).map_err(|error| format!("the tracker's answer is not JSON: {error}"))
    }
}

/// A chunked body joined.
fn dechunk(mut bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end = bytes
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or("a truncated chunked answer")?;
        let size_text = String::from_utf8_lossy(&bytes[..line_end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| "an invalid chunk size")?;
        bytes = &bytes[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        let chunk = bytes.get(..size).ok_or("a truncated chunk")?;
        out.extend_from_slice(chunk);
        bytes = bytes.get(size + 2..).ok_or("a truncated chunk")?;
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
    };

    use super::*;

    /// A tracker on a local port that answers each request with what `answer` gives for its request line, until
    /// `requests` have been answered.
    fn tracker(
        requests: usize,
        answer: impl Fn(&str) -> Vec<u8> + Send + 'static,
    ) -> (Tracker, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming().take(requests) {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                let _ = stream.write_all(&answer(&request));
            }
        });
        (
            Tracker::new(&format!("http://{address}/api/v1/repos/o/r"), None).unwrap(),
            server,
        )
    }

    fn json_answer(body: &str) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    /// CONV-084: a chunked answer is joined chunk by chunk, extensions and all, and a truncated one is refused.
    #[test]
    fn conv_084_a_chunked_answer_is_joined() {
        assert_eq!(
            dechunk(b"4\r\nWiki\r\n5;name=x\r\npedia\r\nA\r\n in chunks\r\n0\r\n\r\n").unwrap(),
            b"Wikipedia in chunks"
        );
        assert_eq!(dechunk(b"0\r\n\r\n").unwrap(), b"");
        assert_eq!(dechunk(b"4\r\nWik").unwrap_err(), "a truncated chunk");
        assert_eq!(dechunk(b"4\r\nWiki").unwrap_err(), "a truncated chunk");
        assert_eq!(
            dechunk(b"4\r\nWiki\r\n").unwrap_err(),
            "a truncated chunked answer"
        );
        assert_eq!(dechunk(b"zz\r\n").unwrap_err(), "an invalid chunk size");
    }

    /// CONV-084: the tracker's titles are listed 50 to a page, and a full page asks for the next.
    #[test]
    fn conv_084_titles_are_listed_page_by_page() {
        let (tracker, server) = tracker(2, |request| {
            let (page, count) = if request.contains("&page=1 ") {
                (1, PAGE)
            } else {
                (2, 3)
            };
            let issues: Vec<Value> = (0..count)
                .map(|index| json!({"title": format!("page {page} issue {index}")}))
                .collect();
            json_answer(&Value::from(issues).to_string())
        });
        // Checked before the join, so a listing that stops early fails here rather than leaving the server waiting.
        let titles = tracker.titles().unwrap();
        assert_eq!(titles.len(), PAGE + 3);
        assert_eq!(
            (titles[0].as_str(), titles[PAGE].as_str()),
            ("page 1 issue 0", "page 2 issue 0")
        );
        server.join().unwrap();
    }

    /// CONV-084: an answer is read to 16 MiB: one of exactly 16 MiB is taken, and one a byte over is refused.
    #[test]
    fn conv_084_an_answer_is_read_to_16_mib() {
        assert_eq!(MAX_ANSWER, 16 << 20);
        let sized = |length: u64| {
            let head = b"HTTP/1.1 200 OK\r\n\r\n[]".to_vec();
            let mut answer = head.clone();
            answer.resize(length as usize, b' ');
            answer
        };
        let (tracker, server) = tracker(2, move |request| {
            sized(if request.contains("limit=50 ") {
                MAX_ANSWER
            } else {
                MAX_ANSWER + 1
            })
        });
        assert_eq!(tracker.support_label().unwrap(), None);
        let error = tracker.open("title", "body", None).unwrap_err();
        server.join().unwrap();
        assert_eq!(error, "the tracker's answer is over 16 MB");
    }
}
