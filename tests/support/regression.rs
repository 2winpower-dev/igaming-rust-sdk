use super::support::*;
use igaming_market_sdk::*;
use std::{
    io::{ErrorKind, Read, Write},
    net::{Shutdown, TcpListener},
    thread,
    time::{Duration, Instant},
};
const BODY: &str = r#"{"providers":[],"total_providers":1}"#;
fn providers(n: &str) -> Result<i64, Error> {
    let (c, h) = serve(
        200,
        JSON,
        format!(r#"{{"providers":[],"total_providers":{n}}}"#),
    );
    let result = c.list_providers().map(|p| p.total_providers);
    h.join().unwrap();
    result
}
#[test]
fn exact_integer_wire() {
    for (s, i) in [
        ("0", 0),
        ("-0", 0),
        ("1", 1),
        ("1.0", 1),
        ("1e0", 1),
        ("100e-2", 1),
        ("9007199254740993", 9007199254740993),
        ("9007199254740993.0", 9007199254740993),
        ("9223372036854775807", i64::MAX),
        ("-9223372036854775808", i64::MIN),
        ("9.223372036854775807e18", i64::MAX),
        ("-92233720368547758080e-1", i64::MIN),
        ("0.00012e5", 12),
    ] {
        assert_eq!(providers(s), Ok(i), "{s}");
    }
    for s in [
        "1.00000000000000001",
        "0.99999999999999999",
        "1.5",
        "1e-400",
        "-1e-400",
        "9223372036854775808",
        "-9223372036854775809",
        "1e400",
        "-1e400",
        "9.223372036854775808e18",
        "-9.223372036854775809e18",
    ] {
        assert_eq!(providers(s), Err(Error::Schema), "{s}");
    }
    assert_eq!(
        providers(&format!("1e{}", "9".repeat(50000))),
        Err(Error::Schema)
    );
    assert_eq!(providers(&format!("1{}e-50000", "0".repeat(50000))), Ok(1));
}
#[test]
fn number_adapter_and_duplicate_keys() {
    for key in [
        r#"$serde_json::private::Number"#,
        r#"\u0024serde_json::private::Number"#,
    ] {
        assert_eq!(
            providers(&format!(r#"{{"{key}":"1"}}"#)),
            Err(Error::Schema)
        );
        let (c, h) = serve(
            200,
            JSON,
            format!(r#"{{"{key}":"1","total_providers":2,"providers":[]}}"#),
        );
        assert_eq!(
            c.list_providers().unwrap().extra["$serde_json::private::Number"],
            "1"
        );
        h.join().unwrap();
    }
    assert_eq!(
        providers(
            r#"{"$serde_json::private::Number":"1","\u0024serde_json::private::Number":"2"}"#
        ),
        Err(Error::InvalidJson)
    );
}
#[test]
fn tax_precision() {
    for (n, valid) in [
        ("0", true),
        ("5e-324", true),
        ("1e-400", false),
        ("-1e-400", false),
        ("1e400", false),
        ("-5e-324", false),
    ] {
        let body = report().to_string().replace(
            "\"reported_tax_ggr_percent\":null",
            &format!("\"reported_tax_ggr_percent\":{n}"),
        );
        let (c, h) = serve(200, VENDOR, body);
        let r = c.get_compliance_report("US");
        h.join().unwrap();
        if valid {
            assert_eq!(
                r.unwrap().taxation.reported_tax_ggr_percent,
                Some(n.parse().unwrap())
            )
        } else {
            assert_eq!(r.unwrap_err(), Error::Schema)
        }
    }
}
fn local(ms: u64) -> (TcpListener, Client) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let c = Client::with_config(
        &format!("http://{}", listener.local_addr().unwrap()),
        Duration::from_millis(ms),
    )
    .unwrap();
    (listener, c)
}
#[test]
fn invalid_wagers_never_connect() {
    let (listener, c) = local(300);
    listener.set_nonblocking(true).unwrap();
    use WageringType::*;
    for kind in [BonusOnly, DepositPlusBonus] {
        let mut cases = vec![
            [0., 0., 1., 90.],
            [-1., 1., 1., 90.],
            [1., -1., 1., 90.],
            [1., 1., 0., 90.],
            [1., 1., -1., 90.],
            [1., f64::MAX, 2., 90.],
            [1., 1., 1., 0.],
            [1., 1., 1., 100.1],
        ];
        if kind == DepositPlusBonus {
            cases.push([f64::MAX, f64::MAX, 0.5, 90.])
        }
        for i in 0..4 {
            for val in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let mut args = [1., 1., 1., 90.];
                args[i] = val;
                cases.push(args);
            }
        }
        for [a, b, m, r] in cases {
            let mut req = WageringRequest::new(a, b, m, r);
            req.wagering_type = kind;
            assert!(serde_json::to_string(&req).is_err());
            assert_eq!(c.calculate_wagering(&req).unwrap_err(), Error::InvalidInput);
        }
    }
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}
#[test]
fn valid_wager_boundaries() {
    use WageringType::*;
    for (kind, a, b, m, r) in [
        (BonusOnly, f64::MAX, f64::MAX, 1., 100.),
        (BonusOnly, 1., 0., 1., 100.),
        (
            DepositPlusBonus,
            0.,
            1.,
            f64::MIN_POSITIVE,
            f64::MIN_POSITIVE,
        ),
    ] {
        let mut req = WageringRequest::new(a, b, m, r);
        req.wagering_type = kind;
        let (c, h) = serve(200, JSON, example("WAGERING").to_string());
        c.calculate_wagering(&req).unwrap();
        assert_eq!(h.join().unwrap().1, serde_json::to_string(&req).unwrap());
    }
}
#[test]
fn representations() {
    for (header, ok) in [
        ("", false),
        ("Content-Type: application/json\r\n", true),
        (
            "Content-Type: Application/JSON; charset=\"UTF-8\"; profile=\"a,b;c\"\r\n",
            true,
        ),
        (
            "Content-Type: application/json; charset=utf-8, text/html\r\n",
            false,
        ),
        ("Content-Type: application/json; charset=latin1\r\n", false),
        ("Content-Type: application/json; x=\"bad\r\n", false),
        ("Content-Type: application/json; x=\r\n", false),
        ("Content-Type: application/json; x=1; X=2\r\n", false),
        ("Content-Type: application/json, text/html\r\n", false),
        (
            "Content-Type: application/json\r\nContent-Type: application/json\r\n",
            false,
        ),
        (
            "Content-Type: application/json\r\nContent-Type: text/html\r\n",
            false,
        ),
    ] {
        let (c, h) = raw(200, header, BODY);
        let r = c.list_providers().map(|p| p.total_providers);
        h.join().unwrap();
        assert_eq!(
            r,
            if ok {
                Ok(1)
            } else {
                Err(Error::UnexpectedContentType)
            },
            "{header}"
        );
    }
    for code in [
        "identity",
        "IDENTITY",
        "gzip",
        "br",
        "deflate",
        "zstd",
        "identity, gzip",
        "identity\r\nContent-Encoding: identity",
        "",
        "bad; param",
    ] {
        let (c, h) = raw(
            200,
            &format!("Content-Type: application/json\r\nContent-Encoding: {code}\r\n"),
            BODY,
        );
        let result = c.list_providers().map(|p| p.total_providers);
        h.join().unwrap();
        assert_eq!(
            result,
            if code.eq_ignore_ascii_case("identity") {
                Ok(1)
            } else {
                Err(Error::UnexpectedContentType)
            },
            "{code}"
        );
    }
}
#[test]
fn chunked_and_length() {
    for n in [2097152, 2097153] {
        let body = format!("{BODY}{}", " ".repeat(n - BODY.len()));
        let (c, h) = raw(
            200,
            "Content-Type: application/json\r\nTransfer-Encoding: chunked\r\n",
            format!("{n:x}\r\n{body}\r\n0\r\n\r\n"),
        );
        let res = c.list_providers().map(|x| x.total_providers);
        h.join().unwrap();
        assert_eq!(
            res,
            if n == 2097152 {
                Ok(1)
            } else {
                Err(Error::ResponseTooLarge)
            }
        );
    }
    for len in ["abc", "999"] {
        let (c, h) = raw(
            200,
            &format!("Content-Type: application/json\r\nContent-Length: {len}\r\n"),
            BODY,
        );
        assert_eq!(c.list_providers().unwrap_err(), Error::Transport);
        h.join().unwrap();
    }
}
const HEAD: &str =
    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n";
#[test]
fn continuous_body_deadline_releases_connection() {
    let (l, c) = local(400);
    let server = thread::spawn(move || {
        let mut conn = accept(&l);
        capture(&conn);
        conn.write_all(HEAD.as_bytes()).unwrap();
        for _ in 0..18 {
            if conn.write_all(b"1\r\n \r\n").is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(70));
        }
        let _ = write!(conn, "{:x}\r\n{BODY}\r\n0\r\n\r\n", BODY.len());
        let read = conn.read(&mut [0]);
        assert!(
            matches!(read, Ok(0))
                || read.is_err_and(|e| matches!(
                    e.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                ))
        );
    });
    let start = Instant::now();
    assert_eq!(c.list_providers().unwrap_err(), Error::Timeout);
    assert!(start.elapsed() < Duration::from_millis(1050));
    server.join().unwrap();
}
#[test]
fn independent_deadlines_and_async_caller() {
    let (l, c) = local(600);
    let slow = c.clone();
    let first = thread::spawn(move || slow.list_providers());
    let stalled = accept(&l);
    capture(&stalled);
    thread::sleep(Duration::from_millis(340));
    let worker = thread::spawn(move || {
        let mut conn = accept(&l);
        capture(&conn);
        thread::sleep(Duration::from_millis(320));
        write!(conn, "{HEAD}{:x}\r\n{BODY}\r\n0\r\n\r\n", BODY.len()).unwrap();
    });
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async move {
            let result = c.list_providers().unwrap();
            assert_eq!(result.total_providers, 1);
            drop(c);
        });
    assert_eq!(first.join().unwrap().unwrap_err(), Error::Timeout);
    worker.join().unwrap();
}

// Keep listening after a response or disconnect so an extra attempt is observable.
#[test]
fn counted_post_delivery() {
    for status in [0, 400, 429, 500, 503, 307] {
        let (listener, c) = local(1500);
        let server = thread::spawn(move || {
            let mut connections = 0;
            let mut requests = Vec::new();
            let mut conn = accept(&listener);
            loop {
                connections += 1;
                let (req, body) = capture(&conn);
                assert_eq!(req.line(), "POST /v1/calculate/wagering HTTP/1.1");
                requests.push(body);
                if status != 0 {
                    write!(conn,"HTTP/1.1 {status} Mock\r\nLocation: /other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                }
                conn.shutdown(Shutdown::Both).unwrap();
                let end = Instant::now() + Duration::from_millis(150);
                loop {
                    match listener.accept() {
                        Ok((s, _)) => {
                            s.set_nonblocking(false).unwrap();
                            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                            s.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
                            conn = s;
                            break;
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            if Instant::now() >= end {
                                return (connections, requests);
                            }
                            thread::sleep(Duration::from_millis(3));
                        }
                        Err(e) => panic!("{e}"),
                    }
                }
                assert!(connections < 3);
            }
        });
        let wager = WageringRequest::new(1., 2., 3., 90.);
        let err = c.calculate_wagering(&wager).unwrap_err();
        let (connections, requests) = server.join().unwrap();
        assert_eq!(connections, 1);
        assert_eq!(requests, [serde_json::to_string(&wager).unwrap()]);
        assert_eq!(
            err,
            if status == 0 {
                Error::Transport
            } else {
                Error::HttpStatus(status)
            }
        );
    }
}

#[test]
fn stale_keep_alive_does_not_duplicate_post() {
    let (l, c) = local(2000);
    let wager = WageringRequest::new(1., 2., 3., 90.);
    let expected = serde_json::to_string(&wager).unwrap();
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        let mut connections = 0;
        for _ in 0..2 {
            let mut s = accept(&l);
            connections += 1;
            let (req, body) = capture(&s);
            assert_eq!(req.method, "POST");
            requests.push(body);
            let payload = example("WAGERING").to_string();
            write!(s,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{payload}",payload.len()).unwrap();
            s.shutdown(Shutdown::Both).unwrap();
        }
        thread::sleep(Duration::from_millis(80));
        assert_eq!(l.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        (connections, requests)
    });
    c.calculate_wagering(&wager).unwrap();
    thread::sleep(Duration::from_millis(80));
    c.calculate_wagering(&wager).unwrap();
    let (connections, requests) = worker.join().unwrap();
    assert_eq!(connections, 2);
    assert_eq!(requests, [expected.clone(), expected]);
}

#[test]
fn prebuilt_value_and_wire_have_distinct_guarantees() {
    let input = r#"{"total_providers":1,"total_providers":2,"providers":[]}"#;
    let value = serde_json::from_str::<serde_json::Value>(input).unwrap();
    assert_eq!(
        ProviderListResponse::try_from(value)
            .unwrap()
            .total_providers,
        2
    );
    let (client, worker) = serve(200, JSON, input);
    assert_eq!(client.list_providers().unwrap_err(), Error::InvalidJson);
    worker.join().unwrap();
    let input = r#"{"deposit_amount":1,"bonus_amount":0,"wagering_multiplier":1,"slot_rtp_percent":100.000000000000000000001}"#;
    let value = serde_json::from_str::<serde_json::Value>(input).unwrap();
    assert_eq!(WageringRequest::try_from(value).unwrap_err(), Error::Schema);
}

#[test]
fn headers_and_first_body_byte_share_deadline() {
    for send_headers in [false, true] {
        let (l, c) = local(350);
        let worker = thread::spawn(move || {
            let mut s = accept(&l);
            capture(&s);
            if send_headers {
                s.write_all(HEAD.as_bytes()).unwrap()
            }
            thread::sleep(Duration::from_millis(650));
        });
        assert_eq!(c.list_providers().unwrap_err(), Error::Timeout);
        worker.join().unwrap();
    }
}
