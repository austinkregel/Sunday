//! The compute-agent-server this device is set up for: its address, how Sunday
//! talks HTTPS, and the list of machines.

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use serde::Deserialize;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};
use url::{Host, Url};

const TIMEOUT: Duration = Duration::from_secs(10);
/// The cookie compute-agent-server keeps its session in.
pub const SESSION_COOKIE: &str = "session";

#[derive(Debug, Clone)]
pub struct Server {
    url: Url,
}

/// A machine, as `GET /api/status` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    client_id: String,
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    pub platform: String,
    pub connected: bool,
    /// When the server last heard from it, in Unix milliseconds; 0 for never.
    last_pong: i64,
}

impl Machine {
    pub fn name(&self) -> &str {
        if self.hostname.is_empty() { &self.client_id } else { &self.hostname }
    }

    pub fn last_seen(&self) -> Option<Timestamp> {
        (self.last_pong > 0).then(|| Timestamp::from_millisecond(self.last_pong).expect("a date the server has seen"))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ListError {
    /// The session has ended.
    SignedOut,
    Failed(String),
}

/// True for an address a browser would let a web page use a security key on: HTTPS,
/// or this same device.
pub fn is_secure(url: &Url) -> bool {
    match (url.scheme(), url.host()) {
        ("https", Some(_)) => true,
        ("http", Some(Host::Domain(d))) => d == "localhost" || d.ends_with(".localhost"),
        _ => false,
    }
}

/// How Sunday names itself to servers. aut.hair lists a person's sign-ins by the system and
/// browser it finds in here, and knows "Linux". Nothing in it tells one device from another.
fn user_agent() -> String {
    format!("Sunday/{} (Linux {})", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH)
}

/// An HTTPS client with its own, empty cookie jar. It hands redirects back instead of
/// following them, so that a failure can be put down to the right host.
pub fn agent(timeout: Duration) -> Agent {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .user_agent(user_agent())
        .build()
        .into()
}

impl Server {
    pub fn parse(address: &str) -> Result<Server, String> {
        let url = Url::parse(address).map_err(|e| format!("{address:?} is not an address: {e}"))?;
        if !is_secure(&url) {
            return Err(format!("{address:?} must start with https://"));
        }
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() {
            return Err(format!("{address:?} must be only the server's address, with nothing after it"));
        }
        Ok(Server { url })
    }

    /// The host name, for showing and for matching cookies.
    pub fn host(&self) -> &str {
        self.url.host_str().expect("checked by parse")
    }

    pub fn origin(&self) -> String {
        self.url.origin().ascii_serialization()
    }

    pub fn at(&self, path: &str) -> Url {
        self.url.join(path).expect("a path on the server")
    }

    pub fn machines(&self, session: &str) -> Result<Vec<Machine>, ListError> {
        #[derive(Deserialize)]
        struct Status {
            clients: Vec<Machine>,
        }
        let failed = |e: ureq::Error| ListError::Failed(e.to_string());
        let mut response = agent(TIMEOUT)
            .get(self.at("/api/status").as_str())
            .header("Cookie", format!("{SESSION_COOKIE}={session}"))
            .call()
            .map_err(failed)?;
        match response.status().as_u16() {
            200 => Ok(response.body_mut().read_json::<Status>().map_err(failed)?.clients),
            401 => Err(ListError::SignedOut),
            code => Err(ListError::Failed(format!("the server answered {code}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_secure_addresses() {
        for good in ["https://machines.example.com", "https://machines.example.com:8443/", "http://machines.localhost:8000"] {
            assert!(Server::parse(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "machines.example.com",
            "http://machines.example.com",
            "http://notlocalhost",
            "https://machines.example.com/dashboard",
            "https://person@machines.example.com",
            "ftp://machines.example.com",
        ] {
            assert!(Server::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_a_machine() {
        let machine: Machine = serde_json::from_str(
            r#"{"clientId":"a1","lastPong":1796779254000,"connected":true,"authenticated":true,"platform":"linux","hostname":"den-pc","cpus":"8"}"#,
        )
        .unwrap();
        assert_eq!((machine.name(), machine.platform.as_str(), machine.connected), ("den-pc", "linux", true));

        // Before an agent has described itself there is only its id.
        let machine: Machine = serde_json::from_str(r#"{"clientId":"a1","lastPong":0,"connected":false}"#).unwrap();
        assert_eq!(machine.name(), "a1");
    }
}
