// SPDX-License-Identifier: MIT
use super::*;
use serde::de::DeserializeOwned;

/// The host supplies the single URL-derived trusted site origin, never Host or
/// forwarded headers. It must reject duplicate headers before map construction
/// (especially Origin, Cookie, Content-Type and expected-account).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub origin: String,
    pub headers: BTreeMap<String, String>,
}
impl Request {
    pub(crate) fn client(&self) -> &str {
        self.headers
            .get("meguri-client")
            .map(String::as_str)
            .unwrap_or("unknown")
    }
    pub(crate) fn new(
        method: String,
        path: String,
        query: String,
        origin: String,
        headers: BTreeMap<String, String>,
    ) -> Self {
        Self {
            method,
            path,
            query,
            origin,
            headers,
        }
    }
}

pub(crate) struct Response {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}
impl Response {
    pub(crate) fn new(status: u16, body: Vec<u8>) -> Self {
        let headers = [
            ("content-type", "application/json; charset=utf-8"),
            ("cache-control", "no-store"),
            ("referrer-policy", "no-referrer"),
            ("x-content-type-options", "nosniff"),
            ("x-frame-options", "DENY"),
            ("content-security-policy", "default-src 'self'; script-src 'self'; style-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; frame-src 'self'; media-src 'self' blob:"),
        ].into_iter().map(|(k,v)| (k.into(),v.into())).collect();
        Self {
            status,
            headers,
            body,
        }
    }
    pub(crate) fn data(value: impl serde::Serialize, created: bool) -> Result<Self> {
        Ok(Self::new(
            if created { 201 } else { 200 },
            serde_json::to_vec(&json!({"data":value}))?,
        ))
    }
    /// Browser errors deliberately do not use U1's native status mapping.
    pub(crate) fn error(error: Error) -> Self {
        if let Error {
            code: "validation_failed",
            field: Some(field),
            ..
        } = error
        {
            return Self::field(field);
        }
        let status = match error.code {
            "authentication_failed" => 401,
            "permission_denied"
            | "origin_rejected"
            | "capability_invalid"
            | "verification_required"
            | "proof_rejected" => 403,
            "username_unavailable"
            | "claim_in_progress"
            | "sole_administrator"
            | "passkey_exists"
            | "passkey_limit"
            | "last_sign_in_method"
            | "password_exists"
            | "stale_authority"
            | "browse_conflict"
            | "conflict"
            | "attachment_conflict"
            | "busy" => 409,
            "validation_failed" | "passkey_invalid" => 422,
            "unsupported_content_type" => 415,
            "request_too_large" => 413,
            "rate_limited" => 429,
            "route_not_found" => 404,
            "invalid_request" | "attachment_invalid" | "attachment_unavailable" => 400,
            "study_unavailable"
            | "storage_unavailable"
            | "storage_version"
            | "provision_unavailable"
            | "admission_closed"
            | "backup_storage_unavailable" => 503,
            _ => 500,
        };
        let mut response = Self::new(
            status,
            json!({"error":{"code":error.code}})
                .to_string()
                .into_bytes(),
        );
        if status == 429 {
            response.headers.insert("retry-after".into(), "300".into());
        }
        response
    }
    pub(super) fn field(field: &'static str) -> Self {
        Self::new(
            422,
            json!({"error":{"code":"validation_failed","field":field}})
                .to_string()
                .into_bytes(),
        )
    }
    pub(super) fn cookie(&mut self, value: &str, seconds: i64) {
        self.headers.insert(
            "set-cookie".into(),
            format!(
                "{COOKIE}={value}; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age={}",
                seconds.max(0)
            ),
        );
    }
}

pub(crate) fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    if body.len() > 16 * 1024 {
        return Err(Error::new("request_too_large"));
    }
    fn depth(value: &Value) -> usize {
        match value {
            Value::Array(a) => 1 + a.iter().map(depth).max().unwrap_or(0),
            Value::Object(a) => 1 + a.values().map(depth).max().unwrap_or(0),
            _ => 0,
        }
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| invalid())?;
    if !value.is_object() || depth(&value) > 16 {
        return Err(invalid());
    }
    // The typed parser must see the original bytes, including duplicate fields.
    serde_json::from_slice(body).map_err(|_| invalid())
}

pub(super) fn content_type(req: &Request) -> Result<()> {
    let value = req
        .headers
        .get("content-type")
        .ok_or(Error::new("unsupported_content_type"))?;
    let mut parts = value.split(';');
    let good = parts
        .next()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"));
    let charset = parts.next().is_none_or(|s| {
        s.trim().split_once('=').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("charset")
                && (v.trim().eq_ignore_ascii_case("utf-8")
                    || v.trim().eq_ignore_ascii_case("\"utf-8\""))
        })
    });
    if !good || !charset || parts.next().is_some() {
        return Err(Error::new("unsupported_content_type"));
    }
    Ok(())
}

pub(super) fn cookie(req: &Request) -> Result<String> {
    let mut found = None;
    for item in req
        .headers
        .get("cookie")
        .map(String::as_str)
        .unwrap_or("")
        .split(';')
    {
        if let Some((name, value)) = item.trim().split_once('=') {
            if name == COOKIE {
                if found.is_some() {
                    return Err(Error::new("authentication_failed"));
                }
                found = Some(value.to_owned());
            }
        }
    }
    found.ok_or(Error::new("authentication_failed"))
}

/// URL syntax/canonicalization is the host's job (URL.origin); this additionally
/// prevents unsafe values from being persisted or interpolated into links.
pub(super) fn check_site(site: &str) -> Result<()> {
    let host = site
        .strip_prefix("https://")
        .ok_or(Error::new("origin_rejected"))?;
    if host.is_empty()
        || host.len() > 253
        || host
            .bytes()
            .any(|b| !b.is_ascii_alphanumeric() && !b".-:[]".contains(&b))
    {
        return Err(Error::new("origin_rejected"));
    }
    Ok(())
}

/// Run for every browser route, including routes supplied by U2b/U2c.
pub(crate) fn check_request(db: &Connection, req: &Request, body: &[u8]) -> Result<()> {
    check_site(&req.origin)?;
    if (!req.query.is_empty() && !(req.path == "/oauth/authorize" && req.method == "GET"))
        || req.path.contains('?')
        || req.path.contains('#')
        || req
            .headers
            .keys()
            .any(|k| k.bytes().any(|b| b.is_ascii_uppercase()))
    {
        return Err(invalid());
    }
    let pinned: Option<String> =
        db.query_row("SELECT origin FROM web_installation WHERE id=1", [], |r| {
            r.get(0)
        })?;
    let claimed: bool = db.query_row("SELECT claimed FROM installation WHERE id=1", [], |r| {
        r.get(0)
    })?;
    if claimed && pinned.is_none() {
        return Err(Error::new("admission_closed"));
    }
    if pinned.as_ref().is_some_and(|s| s != &req.origin) {
        return Err(Error::new("origin_rejected"));
    }
    if req.headers.get("origin").is_some_and(|s| s != &req.origin) {
        return Err(Error::new("origin_rejected"));
    }
    let machine = matches!(
        req.path.as_str(),
        "/mcp" | "/oauth/token" | "/api/mcp/media-upload" | "/api/mcp/collection-download"
    );
    // The authorization entry point is reached by navigation from the client.
    // Its GET only creates pending consent; browser decisions remain same-origin.
    let oauth_navigation = req.method == "GET"
        && req.path == "/oauth/authorize"
        && req.headers.get("sec-fetch-mode").map(String::as_str) == Some("navigate")
        && req.headers.get("sec-fetch-dest").map(String::as_str) == Some("document");
    if !machine
        && req.headers.get("sec-fetch-site").is_some_and(|s| {
            !matches!(s.as_str(), "same-origin" | "none")
                && !(oauth_navigation && s == "cross-site")
        })
    {
        return Err(Error::new("origin_rejected"));
    }
    if req.method == "POST" && !machine {
        if req.headers.get("origin") != Some(&req.origin) {
            return Err(Error::new("origin_rejected"));
        }
        content_type(req)?;
    }
    let limit = if req.path == "/api/mcp/media-upload" {
        8 * 1024 * 1024
    } else if req.path == "/mcp" {
        1024 * 1024
    } else if req.path.starts_with("/api/me/browse/") {
        crate::collection::mcp::MAX_REQUEST_BYTES
    } else {
        16 * 1024
    };
    if body.len() > limit {
        return Err(Error::new("request_too_large"));
    }
    if req.method == "GET" && !body.is_empty() {
        return Err(invalid());
    }
    Ok(())
}
