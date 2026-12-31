// SPDX-License-Identifier: MIT
use crate::{Error, Result};
use serde::Deserialize;

pub(crate) const MAX_CLIENTS: usize = 8;
pub(crate) const MAX_HISTORY: usize = 256;
pub(crate) const MAX_CONFIG_BYTES: usize = 40 * 1024;

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct OperatorClient {
    pub id: String,
    pub redirect: String,
    pub name: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configuration {
    reviewed: bool,
    clients: Vec<OperatorClient>,
}
fn invalid() -> Error { Error::field("mcp_clients") }

/// A deliberately narrow HTTPS subset: exact canonical DNS URLs, no query,
/// credentials, fragments, escapes, ports, wildcards or parser normalization.
/// This checks strings only. Client IDs of unknown applications follow it too.
pub(crate) fn https(value: &str) -> bool {
    if value.len() > 2048 || !value.is_ascii()
        || value.bytes().any(|b| b <= b' ' || b >= 127 || b"%@\\*".contains(&b)) {
        return false;
    }
    let Ok(url) = url::Url::parse(value) else { return false; };
    let Some(url::Host::Domain(host)) = url.host() else { return false; };
    host.contains('.') && !host.ends_with('.')
        && host.split('.').all(|label| !label.is_empty() && label.len() <= 63
            && !label.starts_with('-') && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        && url.scheme() == "https" && url.port().is_none()
        && url.username().is_empty() && url.password().is_none()
        && url.query().is_none() && url.fragment().is_none()
        && url.as_str() == value
        && url.path().bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._~".contains(&b))
}
impl OperatorClient {
    pub(crate) fn validate(&self) -> Result<()> {
        if !https(&self.id) || !https(&self.redirect) || self.id == self.redirect
            || self.name.is_empty() || self.name.len() > 80 || self.name.trim() != self.name
            || !self.name.bytes().all(|b| b.is_ascii_alphanumeric() || b" -._".contains(&b)) {
            return Err(invalid());
        }
        if crate::accounts::oauth::CLIENTS.iter().any(|builtin| self.name.eq_ignore_ascii_case(builtin.name))
            || [&self.id, &self.redirect].iter().any(|url| crate::accounts::oauth::builtin_host(url)) {
            return Err(invalid());
        }
        Ok(())
    }
}
pub(crate) fn parse(json: &str) -> Result<Vec<OperatorClient>> {
    if json.len() > MAX_CONFIG_BYTES { return Err(invalid()); }
    // Deserialize the original text so duplicate fields are never erased.
    let config: Configuration = serde_json::from_str(json).map_err(|_| invalid())?;
    if !config.reviewed || config.clients.is_empty() || config.clients.len() > MAX_CLIENTS {
        return Err(invalid());
    }
    for (i, client) in config.clients.iter().enumerate() {
        client.validate()?;
        if config.clients[..i].iter().any(|other| {
            client.name.eq_ignore_ascii_case(&other.name)
                || [&client.id, &client.redirect].iter().any(|s| *s == &other.id || *s == &other.redirect)
        }) { return Err(invalid()); }
    }
    Ok(config.clients)
}
