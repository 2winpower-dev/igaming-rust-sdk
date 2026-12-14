use igaming_market_sdk::Client;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};
pub const JSON: &str = "application/json";
pub const VENDOR: &str = "application/vnd.2wpower.compliance-report+json";
pub fn example(key: &str) -> Value {
    serde_json::from_str::<Value>(include_str!("../examples.json")).unwrap()[key].take()
}

pub fn report() -> Value {
    json!({
    "schema_version":"1.0",
    "jurisdiction":{"country_code":"BR","country_name":"Brazil","region":"LATAM"},
    "regulators":{"recorded_name":"Example"},
    "licensing":{"recorded_status":"Example","local_license_available":true},
    "taxation":{"reported_tax_ggr_percent":null,"basis":null},
    "restrictions":{"legal_gambling_age":18,"crypto_allowed":false,"credit_cards_allowed":true},
    "provenance":{"kind":"reference_snapshot","profile_url":"https://example.org","data_as_of":null},
    "sources":[{"title":"Example","url":"https://example.org"}],
    "notice":"Informational reference snapshot. Regulatory information has not been independently verified and may be outdated. This report does not certify legal compliance or constitute legal advice."
    })
}

pub fn accept(l: &TcpListener) -> TcpStream {
    l.set_nonblocking(true).unwrap();
    let end = Instant::now() + Duration::from_secs(4);
    loop {
        match l.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                s.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
                return s;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < end => {
                thread::sleep(Duration::from_millis(2))
            }
            Err(e) => panic!("accept failed or timed out {e}"),
        }
    }
}
pub struct Capture {
    pub method: String,
    pub target: String,
    headers: Vec<(String, String)>,
}
impl Capture {
    pub fn line(&self) -> String {
        format!("{} {} HTTP/1.1", self.method, self.target)
    }
    pub fn one(&self, name: &str) -> &str {
        let mut values = self.headers.iter().filter(|(k, _)| k == name);
        let value = &values.next().unwrap().1;
        assert!(values.next().is_none());
        value
    }
}
pub fn capture(conn: &TcpStream) -> (Capture, String) {
    let mut reader = BufReader::new(conn);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let parts: Vec<_> = line.trim_end().split(' ').collect();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[2], "HTTP/1.1");
    let mut req = Capture {
        method: parts[0].into(),
        target: parts[1].into(),
        headers: vec![],
    };
    let mut n = 0;
    loop {
        let mut header = String::new();
        assert_ne!(reader.read_line(&mut header).unwrap(), 0);
        if header == "\r\n" {
            break;
        }
        let (k, v) = header.split_once(':').unwrap();
        if k.eq_ignore_ascii_case("content-length") {
            n = v.trim().parse().unwrap()
        }
        req.headers.push((k.to_ascii_lowercase(), v.trim().into()));
    }
    assert_eq!(req.one("accept-encoding"), "identity");
    let mut data = vec![0; n];
    reader.read_exact(&mut data).unwrap();
    (req, String::from_utf8(data).unwrap())
}
pub fn serve(
    status: u16,
    mime: &str,
    body: impl AsRef<[u8]>,
) -> (Client, thread::JoinHandle<(Capture, String)>) {
    raw(status, &format!("Content-Type: {mime}\r\n"), body)
}
pub fn raw(
    status: u16,
    fields: &str,
    body: impl AsRef<[u8]>,
) -> (Client, thread::JoinHandle<(Capture, String)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/prefix", listener.local_addr().unwrap());
    let client = Client::with_config(&base, Duration::from_secs(5)).unwrap();
    let headers = format!(
        "HTTP/1.1 {status} Mock\r\nLocation: {base}/other\r\n{fields}Connection: close\r\n\r\n"
    );
    let bytes = body.as_ref().to_vec();
    let handle = thread::spawn(move || {
        let mut conn = accept(&listener);
        let request = capture(&conn);
        conn.write_all(headers.as_bytes()).unwrap();
        let _ = conn.write_all(&bytes);
        request
    });
    (client, handle)
}
