//! Plumb public API client (https://plumbphp.dev/api/v1). No API key needed.

use serde_json::{Map, Value};
use std::time::Duration;

const BASE_URL: &str = "https://plumbphp.dev/api/v1";

/// A failed Plumb request, with the message shown to the user.
#[derive(Debug)]
pub struct ApiError {
    pub message: String,
}

impl ApiError {
    pub fn from_response(status: u16, body: &Value, retry_after: Option<&str>) -> Self {
        let field = |key| body.get(key).filter(|v: &&Value| !v.is_null());
        let mut message = field("message")
            .or_else(|| field("error"))
            .map(stringify)
            .unwrap_or_else(|| default_message(status).to_string());

        if let Some(since) = field("stale_since") {
            message.push_str(&format!(" Stale since {}.", stringify(since)));
        }

        let retry_after = retry_after
            .filter(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|h| h.parse::<u64>().ok());

        if let Some(seconds) = retry_after {
            message.push_str(&format!(" Retry after {seconds}s."));
        }

        Self { message }
    }

    fn transport(message: String) -> Self {
        Self { message }
    }
}

fn default_message(status: u16) -> &'static str {
    match status {
        404 => "Package not found.",
        422 => "Scan results are stale.",
        429 => "Rate limit exceeded (120 GET requests/minute).",
        503 => "Daily scan budget exhausted.",
        _ => "Plumb API request failed.",
    }
}

/// Flatten an API payload value (string or array) into a readable message.
fn stringify(value: &Value) -> String {
    match value {
        Value::Array(_) | Value::Object(_) => value.to_string(),
        _ => text(value),
    }
}

/// A scalar the way PHP's `(string)` cast prints it.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "1".into(),
        Value::Bool(false) | Value::Null => String::new(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => (f as i64).to_string(),
            _ => n.to_string(),
        },
        Value::Array(_) | Value::Object(_) => "Array".into(),
    }
}

pub struct Client {
    base: String,
    agent: ureq::Agent,
}

impl Client {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build();
        Self {
            // ponytail: env override exists for the integration tests' mock server.
            base: std::env::var("PLUMP_API_URL").unwrap_or_else(|_| BASE_URL.into()),
            agent: config.into(),
        }
    }

    /// GET /packages/{vendor}/{name}: a package and its most recent completed scan.
    pub fn get_package(&self, vendor: &str, name: &str) -> Result<Value, ApiError> {
        self.request(false, &format!("/packages/{vendor}/{name}"), &[])
    }

    /// GET /packages/{vendor}/{name}/history: historical scans, newest first.
    pub fn get_history(
        &self,
        vendor: &str,
        name: &str,
        sort: &str,
        page_size: i64,
    ) -> Result<Value, ApiError> {
        let query = [
            ("sort", sort.to_string()),
            ("page[size]", page_size.to_string()),
        ];
        self.request(false, &format!("/packages/{vendor}/{name}/history"), &query)
    }

    /// POST /packages/{vendor}/{name}: queue a scan (202) or get a fresh cached one (200).
    /// The status code is returned under `_http_status`.
    pub fn trigger_scan(&self, vendor: &str, name: &str) -> Result<Value, ApiError> {
        self.request(true, &format!("/packages/{vendor}/{name}"), &[])
    }

    fn request(&self, post: bool, path: &str, query: &[(&str, String)]) -> Result<Value, ApiError> {
        let url = format!("{}{}", self.base, path);
        let response = if post {
            self.agent
                .post(&url)
                .header("Accept", "application/json")
                .query_pairs(query.iter().map(|(k, v)| (*k, v.as_str())))
                .send_empty()
        } else {
            self.agent
                .get(&url)
                .header("Accept", "application/json")
                .query_pairs(query.iter().map(|(k, v)| (*k, v.as_str())))
                .call()
        };
        let mut response =
            response.map_err(|e| ApiError::transport(format!("Plumb request failed: {e}")))?;

        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|h| h.to_str().ok())
            .map(str::to_string);
        let body = response.body_mut().read_to_string().unwrap_or_default();
        let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);

        if status >= 400 {
            return Err(ApiError::from_response(
                status,
                &body,
                retry_after.as_deref(),
            ));
        }

        let mut data = match body {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        data.insert("_http_status".into(), status.into());
        Ok(Value::Object(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn uses_a_string_message_verbatim() {
        let e = ApiError::from_response(400, &json!({"message": "Bad request."}), None);
        assert_eq!(e.message, "Bad request.");
    }

    #[test]
    fn falls_back_to_a_default_message_per_status_code() {
        let msg = |s| ApiError::from_response(s, &json!([]), None).message;
        assert_eq!(msg(404), "Package not found.");
        assert_eq!(msg(429), "Rate limit exceeded (120 GET requests/minute).");
        assert_eq!(msg(503), "Daily scan budget exhausted.");
        assert_eq!(msg(500), "Plumb API request failed.");
    }

    #[test]
    fn appends_stale_since() {
        let body =
            json!({"message": "Scan results are stale.", "stale_since": "2026-07-01T00:00:00Z"});
        let e = ApiError::from_response(422, &body, None);
        assert_eq!(
            e.message,
            "Scan results are stale. Stale since 2026-07-01T00:00:00Z."
        );
    }

    #[test]
    fn parses_and_appends_retry_after() {
        let e = ApiError::from_response(503, &json!({}), Some("900"));
        assert_eq!(e.message, "Daily scan budget exhausted. Retry after 900s.");
    }

    #[test]
    fn ignores_a_non_numeric_retry_after() {
        let e = ApiError::from_response(503, &json!({}), Some("not-a-number"));
        assert_eq!(e.message, "Daily scan budget exhausted.");
    }

    #[test]
    fn json_encodes_array_messages() {
        let e = ApiError::from_response(400, &json!({"error": {"name": ["a/b"]}}), None);
        assert_eq!(e.message, r#"{"name":["a/b"]}"#);
    }

    #[test]
    fn casts_scalars_like_php() {
        assert_eq!(text(&json!(92)), "92");
        assert_eq!(text(&json!(92.0)), "92");
        assert_eq!(text(&json!(92.5)), "92.5");
        assert_eq!(text(&json!(true)), "1");
        assert_eq!(text(&json!(false)), "");
    }
}
