use igaming_market_sdk::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

#[path = "support/regression.rs"]
mod regression;
mod support;
use support::*;
macro_rules! check {
($key:expr,$mime:expr,$path:expr,$method:ident($($arg:expr),*))=>{{
let (c,h)=serve(200,$mime,example($key).to_string());
let response=c.$method($($arg),*).unwrap();
let (headers,body)=h.join().unwrap();
assert_eq!(headers.line(),concat!($path," HTTP/1.1"));
assert_eq!(headers.one("accept"),$mime);
(response,headers,body)
}}
}

#[test]
fn directory() {
    assert_eq!(
        check!(
            "GEO",
            JSON,
            "GET /prefix/v1/geo?country=BR",
            get_geo_profile("bR")
        )
        .0
        .currency
        .code,
        "BRL"
    );
    assert_eq!(
        check!(
            "PROVIDERS",
            JSON,
            "GET /prefix/v1/providers",
            list_providers()
        )
        .0
        .providers
        .len(),
        1
    );
    assert!(
        !check!("CATALOG", JSON, "GET /prefix/v1/catalog", get_catalog())
            .0
            .entries
            .is_empty()
    );
    assert_eq!(
        check!(
            "SEARCH",
            JSON,
            "GET /prefix/v1/games/search?q=a+%26%23%2B%3F%C3%A9",
            search_games(Some("a &#+?é"))
        )
        .0
        .items
        .len(),
        1
    );
    check!(
        "SEARCH",
        JSON,
        "GET /prefix/v1/games/search",
        search_games(None)
    );
}
#[test]
fn post() {
    let request = WageringRequest::new(100., 50., 35., 96.2);
    let (_, headers, body) = check!(
        "WAGERING",
        JSON,
        "POST /prefix/v1/calculate/wagering",
        calculate_wagering(&request)
    );
    assert_eq!(headers.one("content-type"), JSON);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"deposit_amount":100.,"bonus_amount":50.,"wagering_multiplier":35.,"slot_rtp_percent":96.2,"wagering_type":"bonus_only"})
    );
}

#[test]
fn compliance() {
    let (c, h) = serve(200, VENDOR, report().to_string());
    assert_eq!(
        c.get_compliance_report("br").unwrap().provenance.data_as_of,
        None
    );
    let headers = h.join().unwrap().0;
    assert_eq!(
        headers.line(),
        "GET /prefix/v1/compliance-report?country=BR HTTP/1.1"
    );
    assert_eq!(headers.one("accept"), VENDOR);
    let (c, h) = serve(200, JSON, "invalid");
    assert_eq!(
        c.get_compliance_report("BR").unwrap_err(),
        Error::UnexpectedContentType
    );
    h.join().unwrap();
}
#[test]
fn closed_report() {
    for (path, value) in [
        ("/schema_version", json!("2.0")),
        ("/notice", json!("x")),
        ("/jurisdiction/country_code", json!("Br")),
        ("/jurisdiction/region", json!("")),
        ("/regulators/recorded_name", json!("a".repeat(257))),
        ("/sources/0/url", json!("https:///x")),
        ("/provenance/data_as_of", json!("2025-02-29")),
        ("/taxation/basis", json!("")),
        ("/taxation/reported_tax_ggr_percent", json!(-0.1)),
        ("/restrictions/legal_gambling_age", json!(-1)),
        (
            "/sources",
            Value::Array(vec![report()["sources"][0].clone(); 9]),
        ),
    ] {
        let mut r = report();
        *r.pointer_mut(path).unwrap() = value;
        assert_eq!(
            ComplianceReport::try_from(r).unwrap_err(),
            Error::Schema,
            "{path}"
        );
    }
    for path in [
        "",
        "/jurisdiction",
        "/licensing",
        "/regulators",
        "/taxation",
        "/restrictions",
        "/sources/0",
        "/provenance",
    ] {
        let mut r = report();
        r.pointer_mut(path).unwrap()["x"] = json!(null);
        assert!(ComplianceReport::try_from(r).is_err());
    }
    let mut r = report();
    r["provenance"]
        .as_object_mut()
        .unwrap()
        .remove("data_as_of");
    assert!(ComplianceReport::try_from(r).is_err());
}
#[test]
fn statuses_and_no_redirects() {
    for status in [301, 302, 307, 400, 404, 406, 422, 429, 500, 503] {
        let (c, h) = serve(status, JSON, "sensitive".repeat(3000));
        let error = c.list_providers().unwrap_err();
        assert_eq!(error, Error::HttpStatus(status));
        assert!(!format!("{error} {error:?}").contains("sensitive"));
        h.join().unwrap();
    }
}
#[test]
fn timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::with_config(
        &format!("http://{}", listener.local_addr().unwrap()),
        Duration::from_millis(100),
    )
    .unwrap();
    assert_eq!(client.list_providers().unwrap_err(), Error::Timeout);
}
#[test]
fn stream_limit() {
    let (c, h) = serve(200, JSON, vec![b' '; 2097153]);
    assert_eq!(c.list_providers().unwrap_err(), Error::ResponseTooLarge);
    h.join().unwrap();
}
#[test]
fn strict_wire() {
    for body in [
        r#"{"a":1,"a":2}"#,
        r#"{"extra":[{"a":1,"\u0061":2}]}"#,
        r#"{"a":"\ud800"}"#,
        "{",
        "{} {}",
        &format!("{}{}", "[".repeat(150), "]".repeat(150)),
    ] {
        let (c, h) = serve(200, JSON, body);
        assert_eq!(c.list_providers().unwrap_err(), Error::InvalidJson);
        h.join().unwrap();
    }
    let (c, h) = serve(
        200,
        "APPLICATION/JSON; charset=utf-8",
        r#"{"total_providers":0,"providers":[],"Providers":{"x":1}}"#,
    );
    assert_eq!(c.list_providers().unwrap().extra["Providers"]["x"], 1);
    h.join().unwrap();
}
#[test]
fn schema() {
    for body in [
        json!({"Total_providers":0,"providers":[]}),
        json!({"total_providers":null,"providers":[]}),
        json!({"total_providers":0.5,"providers":[]}),
        json!([]),
    ] {
        assert!(ProviderListResponse::try_from(body).is_err())
    }
    let mut item = example("PROVIDERS")["providers"][0].take();
    item["name_ru"] = Value::Null;
    assert!(
        ProviderItem::try_from(item.clone())
            .unwrap()
            .name_ru
            .is_none()
    );
    item.as_object_mut().unwrap().remove("name_ru");
    assert!(ProviderItem::try_from(item).is_err());
    for val in [json!("unknown"), json!({"bonus_only":null}), json!(null)] {
        let mut response = example("WAGERING");
        response["wagering_type"] = val;
        assert!(WageringCalculationResponse::try_from(response).is_err())
    }
}
#[test]
fn local_validation() {
    fn thread_safe<T: Send + Sync>() {}
    thread_safe::<Client>();
    for base in [
        "ftp://host",
        "https://user:pass@host",
        "https://@host",
        "https://host?",
        "https://host#",
        "http://localhost",
        "http://127.1",
        "http://2130706433",
        "http://192.0.2.1",
        "http://[::2]",
        "https:///host",
        "https://host\\a",
    ] {
        assert!(
            matches!(
                Client::with_config(base, Duration::from_secs(1)),
                Err(Error::InvalidConfiguration)
            ),
            "{base}"
        );
    }
    let c = Client::with_config("http://[::1]:1", Duration::from_secs(1)).unwrap();
    for bad in ["", "a", " AB", "ab ", "é", "1X", "a&"] {
        assert_eq!(c.get_geo_profile(bad).unwrap_err(), Error::InvalidInput)
    }
    for bad in [f64::NAN, f64::INFINITY, 0., -1., 100.1] {
        assert_eq!(
            c.calculate_wagering(&WageringRequest::new(1., 0., 1., bad))
                .unwrap_err(),
            Error::InvalidInput
        );
    }
    let mut req = WageringRequest::new(1., 1., 1., 100.);
    req.extra.insert("deposit_amount".into(), json!(42));
    assert_eq!(c.calculate_wagering(&req).unwrap_err(), Error::InvalidInput);
}

#[test]
fn delayed_body() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let c = Client::with_config(
        &format!("http://{}", listener.local_addr().unwrap()),
        Duration::from_millis(250),
    )
    .unwrap();
    let worker = thread::spawn(move || {
        let mut conn = accept(&listener);
        conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut line = String::new();
        let mut reader = BufReader::new(&conn);
        while !line.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut line).unwrap(), 0)
        }
        conn.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{",
        )
        .unwrap();
        thread::sleep(Duration::from_millis(550));
    });
    let result = c.list_providers();
    worker.join().unwrap();
    assert_eq!(result.unwrap_err(), Error::Timeout);
}

#[test]
fn exact_size_limit() {
    let mut bytes = br#"{"total_providers":1.0,"providers":[]}"#.to_vec();
    bytes.resize(2097152, b' ');
    let (c, h) = serve(200, JSON, bytes);
    assert_eq!(c.list_providers().unwrap().total_providers, 1);
    h.join().unwrap();
}

#[test]
fn request_serialization() {
    let mut r = WageringRequest::new(1., 0., 1., 100.);
    r.wagering_type = WageringType::DepositPlusBonus;
    r.extra.insert("extension".into(), json!({"x":1}));
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["extension"]["x"], 1);
    assert_eq!(v["wagering_type"], "deposit_plus_bonus");
    r.extra.insert("deposit_amount".into(), json!(2));
    assert!(serde_json::to_string(&r).is_err());
    for invalid in [
        WageringRequest::new(-1., 1., 1., 100.),
        WageringRequest::new(0., -1., 1., 100.),
        WageringRequest::new(0., 1., f64::NEG_INFINITY, 100.),
    ] {
        assert!(serde_json::to_string(&invalid).is_err());
    }
}

#[test]
fn input_and_response_boundaries() {
    assert!(Client::with_config("https://example.org", Duration::ZERO).is_err());
    let mut r = report();
    r["jurisdiction"]["region"] = json!("x".repeat(120));
    r["sources"] = Value::Array(vec![r["sources"][0].clone(); 8]);
    r["taxation"]["reported_tax_ggr_percent"] = json!(0);
    r["provenance"]["data_as_of"] = json!("2024-02-29");
    assert!(ComplianceReport::try_from(r).is_ok());
    let mut cat = example("CATALOG");
    cat["data_policy"]["unknown"] = json!(false);
    assert!(CatalogResponse::try_from(cat).is_err());
    let mut p = example("PROVIDERS");
    p["providers"][0]["entry_type"] = json!("game_category");
    assert!(ProviderListResponse::try_from(p).is_err());
}

// The external verifier supplies additional cases evaluated by Draft 2020-12.
// The ordinary Cargo run always exercises the seven wire captures below.
#[test]
fn contract_wire() {
    for key in [
        "GEO",
        "PROVIDERS",
        "CATALOG",
        "SEARCH",
        "DEFAULT",
        "WAGERING",
        "REPORT",
    ] {
        let sample = match key {
            "REPORT" => report(),
            "DEFAULT" => example("SEARCH"),
            _ => example(key),
        };
        let mime = if key == "REPORT" { VENDOR } else { JSON };
        let (c, h) = serve(200, mime, sample.to_string());
        operation(&c, key).unwrap();
        let (req, body) = h.join().unwrap();
        let content = if key == "WAGERING" {
            Some(req.one("content-type"))
        } else {
            None
        };
        println!(
            "WIRE {}",
            json!({"key":key,"method":req.method,"target":req.target,"accept":req.one("accept"),"type":content,"body":body})
        );
    }
    if let Some(path) = std::env::var_os("SDK_NUMERIC_CASES") {
        check_numeric_cases(&path);
    }
    if let Some(path) = std::env::var_os("SDK_CONTRACT_CASES") {
        let cases: Vec<(String, String, String, bool)> =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for (index, (key, mime, body, valid)) in cases.iter().enumerate() {
            let result = if key == "REQUEST" {
                WageringRequest::try_from(serde_json::from_str::<Value>(body).unwrap()).map(|_| ())
            } else {
                let (c, h) = serve(200, mime, body);
                let result = operation(&c, key);
                h.join().unwrap();
                result
            };
            assert_eq!(
                result,
                if *valid { Ok(()) } else { Err(Error::Schema) },
                "case {index} {key} {body}"
            );
        }
        println!("CASES {}", cases.len());
    }
}
fn operation(c: &Client, key: &str) -> Result<(), Error> {
    match key {
        "GEO" => {
            c.get_geo_profile("br")?;
        }
        "PROVIDERS" => {
            c.list_providers()?;
        }
        "CATALOG" => {
            c.get_catalog()?;
        }
        "SEARCH" => {
            c.search_games(Some("a &+#"))?;
        }
        "DEFAULT" => {
            c.search_games(None)?;
        }
        "WAGERING" => {
            c.calculate_wagering(&WageringRequest::new(100., 50., 35., 96.2))?;
        }
        "REPORT" => {
            c.get_compliance_report("br")?;
        }
        _ => panic!("unexpected test operation"),
    }
    Ok(())
}

// Bodies remain opaque strings until the public HTTP client receives them.
// Compare the returned integer or binary64 bits, including the sign of zero.
fn check_numeric_cases(path: &std::ffi::OsStr) {
    let cases: Vec<(String, String, Option<String>)> =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for (index, (kind, body, expected)) in cases.iter().enumerate() {
        let (client, worker) = serve(200, JSON, body);
        let actual = match kind.as_str() {
            "integer" => client
                .list_providers()
                .map(|p| p.total_providers.to_string()),
            "number" => client
                .calculate_wagering(&WageringRequest::new(1., 1., 1., 90.))
                .map(|r| format!("{:016x}", r.house_edge_percent.to_bits())),
            _ => panic!("unknown numeric case"),
        };
        worker.join().unwrap();
        assert_eq!(
            actual,
            expected.clone().ok_or(Error::Schema),
            "numeric oracle mismatch at {index}"
        );
    }
    println!("NUMERIC {}", cases.len());
}
