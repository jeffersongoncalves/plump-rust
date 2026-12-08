use mockito::{Matcher, Server};
use std::process::Command;

fn plump(server: &Server, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_plump"))
        .args(args)
        .env("PLUMP_API_URL", server.url())
        .env("COLUMNS", "80")
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn shows_a_package_s_scores() {
    let mut server = Server::new();
    let mock = server
        .mock("GET", "/packages/vendor/pkg")
        .match_header("accept", "application/json")
        .with_body(
            r#"{"data":{"composer_name":"vendor/pkg","description":"A package",
            "canonical_repository_url":"https://github.com/vendor/pkg","is_abandoned":false,
            "last_scanned_at":"2026-07-01T00:00:00Z","latest_scan":{"scanned_at":"2026-07-01T00:00:00Z",
            "reference_version":"1.0.0","scores":{"composite":92,"security":95,"maintenance":90,"ecosystem":88}}}}"#,
        )
        .create();

    let (code, out) = plump(&server, &["show", "vendor/pkg"]);
    mock.assert();
    assert_eq!(code, 0, "{out}");
    let line = |label: &str, value: &str| {
        let dots = 76 - label.len() - value.len() - 2;
        format!("  {label} {} {value}\n", ".".repeat(dots))
    };
    assert!(out.contains(&line("Package", "vendor/pkg")), "{out}");
    assert!(out.contains(&line("Abandoned", "no")), "{out}");
    assert!(out.contains(&line("Reference", "1.0.0")), "{out}");
    assert!(out.contains(&line("Composite score", "92")), "{out}");
}

#[test]
fn warns_when_there_is_no_completed_scan() {
    let mut server = Server::new();
    server
        .mock("GET", "/packages/vendor/pkg")
        .with_body(r#"{"data":{"composer_name":"vendor/pkg","latest_scan":null}}"#)
        .create();

    let (code, out) = plump(&server, &["show", "vendor/pkg"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("  WARN  No completed scan yet for vendor/pkg. Run: plump scan vendor/pkg."),
        "{out}"
    );
}

#[test]
fn rejects_an_invalid_package_name() {
    let server = Server::new();
    let (code, out) = plump(&server, &["show", "invalid"]);
    assert_eq!(code, 1);
    assert!(
        out.contains("  ERROR  Invalid package name invalid. Expected format: vendor/name."),
        "{out}"
    );
}

#[test]
fn surfaces_api_errors() {
    let mut server = Server::new();
    server
        .mock("GET", "/packages/vendor/missing")
        .with_status(404)
        .with_body("{}")
        .create();

    let (code, out) = plump(&server, &["show", "vendor/missing"]);
    assert_eq!(code, 1);
    assert!(out.contains("  ERROR  Package not found."), "{out}");
}

#[test]
fn reports_a_queued_scan() {
    let mut server = Server::new();
    let mock = server
        .mock("POST", "/packages/vendor/pkg")
        .with_status(202)
        .with_body(r#"{"data":{"status":"queued"}}"#)
        .create();

    let (code, out) = plump(&server, &["scan", "vendor/pkg"]);
    mock.assert();
    assert_eq!(code, 0);
    assert!(out.contains("  INFO  Scan queued for vendor/pkg."), "{out}");
}

#[test]
fn reports_a_cached_scan() {
    let mut server = Server::new();
    server
        .mock("POST", "/packages/vendor/pkg")
        .with_body("{}")
        .create();

    let (code, out) = plump(&server, &["scan", "vendor/pkg"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("Cached scan for vendor/pkg is already fresh."),
        "{out}"
    );
}

#[test]
fn surfaces_a_budget_exhausted_error() {
    let mut server = Server::new();
    server
        .mock("POST", "/packages/vendor/pkg")
        .with_status(503)
        .with_header("Retry-After", "3600")
        .with_body(r#"{"message":"Daily scan budget exhausted."}"#)
        .create();

    let (code, out) = plump(&server, &["scan", "vendor/pkg"]);
    assert_eq!(code, 1);
    assert!(
        out.contains("Daily scan budget exhausted. Retry after 3600s."),
        "{out}"
    );
}

#[test]
fn lists_scan_history() {
    let mut server = Server::new();
    let mock = server
        .mock("GET", "/packages/vendor/pkg/history")
        .match_query(Matcher::AllOf(vec![
            Matcher::UrlEncoded("sort".into(), "-scanned_at".into()),
            Matcher::UrlEncoded("page[size]".into(), "20".into()),
        ]))
        .with_body(
            r#"{"data":[
            {"id":2,"scanned_at":"2026-07-01","reference_version":"1.1.0","scores":{"composite":90,"security":91,"maintenance":89,"ecosystem":88}},
            {"id":1,"scanned_at":"2026-06-01","reference_version":"1.0.0","scores":{"composite":85,"security":86,"maintenance":84,"ecosystem":83}}]}"#,
        )
        .create();

    let (code, out) = plump(&server, &["history", "vendor/pkg"]);
    mock.assert();
    assert_eq!(code, 0);
    assert!(
        out.contains(
            "+----+------------+---------+-----------+----------+-------------+-----------+\n\
             | ID | Scanned at | Version | Composite | Security | Maintenance | Ecosystem |\n\
             +----+------------+---------+-----------+----------+-------------+-----------+\n\
             | 2  | 2026-07-01 | 1.1.0   | 90        | 91       | 89          | 88        |\n"
        ),
        "{out}"
    );
    assert!(out.contains("  INFO  2 scan(s) for vendor/pkg."), "{out}");
}

#[test]
fn warns_when_there_is_no_scan_history() {
    let mut server = Server::new();
    server
        .mock("GET", "/packages/vendor/pkg/history")
        .match_query(Matcher::Any)
        .with_body(r#"{"data":[]}"#)
        .create();

    let (code, out) = plump(&server, &["history", "vendor/pkg"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("  WARN  No scan history for vendor/pkg."),
        "{out}"
    );
}

#[test]
fn clamps_the_page_size_option_to_100() {
    let mut server = Server::new();
    let mock = server
        .mock("GET", "/packages/vendor/pkg/history")
        .match_query(Matcher::AllOf(vec![
            Matcher::UrlEncoded("sort".into(), "-name".into()),
            Matcher::UrlEncoded("page[size]".into(), "100".into()),
        ]))
        .with_body(r#"{"data":[]}"#)
        .create();

    let (code, _) = plump(
        &server,
        &["history", "vendor/pkg", "--sort=-name", "--limit=500"],
    );
    mock.assert();
    assert_eq!(code, 0);
}

#[test]
fn lists_every_command() {
    let server = Server::new();
    let (code, out) = plump(&server, &["--help"]);
    assert_eq!(code, 0);
    for cmd in ["show", "scan", "history", "self-update"] {
        assert!(out.contains(cmd), "{out}");
    }
}

#[test]
fn missing_argument_exits_1() {
    let server = Server::new();
    let (code, _) = plump(&server, &["show"]);
    assert_eq!(code, 1);
}
