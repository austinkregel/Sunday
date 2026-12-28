//! The compute-agent-server this device is set up for: its address, how Sunday
//! talks HTTPS, and the list of machines.

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use rustls_platform_verifier::BuilderVerifierExt;
use serde::{Deserialize, Serialize};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};
use url::{Host, Url};

const TIMEOUT: Duration = Duration::from_secs(10);
/// A report can be megabytes, on a slow network.
const REPORT_TIMEOUT: Duration = Duration::from_secs(120);
/// The cookie compute-agent-server keeps its session in.
pub const SESSION_COOKIE: &str = "session";

#[derive(Debug, Clone)]
pub struct Server {
    url: Url,
}

/// A machine, as `GET /api/status` and the dashboard's `client_list` describe it.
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
    /// How long the last message to it and back took, in milliseconds. The server leaves it
    /// out until it knows.
    #[serde(default, rename = "pingRttMs")]
    pub round_trip: Option<u32>,
    #[serde(default)]
    capabilities: Capabilities,
    /// What the server may ask of it, for a machine with a key of its own.
    device_scope: Option<String>,
}

/// What a machine's agent says it can do. It says nothing for a moment after it connects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
struct Capabilities {
    login: Option<Capability>,
    /// Sunshine, for streaming games. Agents before 0.0.60 say nothing of it.
    sunshine: Option<Capability>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Capability {
    state: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    meta: Meta,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
struct Meta {
    /// The accounts that the machine opens without their password.
    #[serde(default)]
    passwordless: Vec<String>,
    /// Sunshine's: where the device reaches it.
    address: Option<String>,
    port: Option<u16>,
}

/// Where Sunshine is on a machine, for Moonlight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sunshine {
    pub address: String,
    pub port: u16,
}

impl Machine {
    pub fn id(&self) -> &str {
        &self.client_id
    }

    /// Whether Sunday can open a terminal on it, or why not.
    pub fn terminal(&self) -> Result<(), &str> {
        match &self.capabilities.login {
            Some(login) if login.state == "enabled" => Ok(()),
            Some(login) => Err(&login.detail),
            None => Err("its agent doesn't offer them yet"),
        }
    }

    /// Where its games can be streamed from, or why not. `None` when its agent says nothing of
    /// it.
    pub fn sunshine(&self) -> Option<Result<Sunshine, &str>> {
        let sunshine = self.capabilities.sunshine.as_ref()?;
        if sunshine.state != "enabled" {
            return Some(Err(&sunshine.detail));
        }
        Some(match (&sunshine.meta.address, sunshine.meta.port) {
            (Some(address), Some(port)) => Ok(Sunshine { address: address.clone(), port }),
            _ => Err("its agent says Sunshine runs there, but not where to reach it"),
        })
    }

    /// Whether it asks for this account's password.
    pub fn asks_password(&self, account: &str) -> bool {
        !self.capabilities.login.as_ref().is_some_and(|login| login.meta.passwordless.iter().any(|a| a == account))
    }

    /// It only reports, as a Sunday device does (docs/decisions.md D57): nothing can be opened on it.
    fn only_reports(&self) -> bool {
        self.device_scope.as_deref() == Some("reporting")
    }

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

/// A code that registers one device, once. Whoever has it can use it, so it can't be printed.
pub struct PairingCode(String);

impl PairingCode {
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairingCode(…)")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CodeError {
    SignedOut,
    /// It is from before there were codes.
    OldServer,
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
pub fn user_agent() -> String {
    format!("Sunday/{} (Linux {})", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH)
}

/// How Sunday checks who it talks to: with the system's certificates.
pub fn tls() -> rustls::ClientConfig {
    rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .and_then(|builder| builder.with_platform_verifier())
        .expect("the system's certificates can be read")
        .with_no_client_auth()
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

    /// An address as a person types it, where `https://` can be left out. The error says what
    /// to type instead.
    pub fn typed(text: &str) -> Result<Server, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Enter your server's address.".to_owned());
        }
        let address = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
        let Ok(url) = Url::parse(&address) else {
            return Err("That isn't an address. It looks like machines.example.com.".to_owned());
        };
        if !is_secure(&url) {
            return Err("Sunday only talks to a server over https://.".to_owned());
        }
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() {
            return Err("Only the server's address: leave out what comes after it.".to_owned());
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

    /// The machines that something can be opened on, or could be.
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
            200 => {
                let mut machines = response.body_mut().read_json::<Status>().map_err(failed)?.clients;
                machines.retain(|machine| !machine.only_reports());
                Ok(machines)
            }
            401 => Err(ListError::SignedOut),
            code => Err(ListError::Failed(format!("the server answered {code}"))),
        }
    }

    /// A code with which this device can be registered, only to report.
    pub fn pairing_code(&self, session: &str) -> Result<PairingCode, CodeError> {
        #[derive(Serialize)]
        struct Request {
            scope: &'static str,
        }
        #[derive(Deserialize)]
        struct Made {
            code: String,
        }
        let failed = |e: ureq::Error| CodeError::Failed(e.to_string());
        let mut response = agent(TIMEOUT)
            .post(self.at("/api/devices/codes").as_str())
            .header("Cookie", format!("{SESSION_COOKIE}={session}"))
            .send_json(Request { scope: "reporting" })
            .map_err(failed)?;
        match response.status().as_u16() {
            201 => Ok(PairingCode(response.body_mut().read_json::<Made>().map_err(failed)?.code)),
            401 => Err(CodeError::SignedOut),
            404 => Err(CodeError::OldServer),
            429 => Err(CodeError::Failed("the server has given out too many codes; try again in 10 minutes".to_owned())),
            code => Err(CodeError::Failed(format!("the server answered {code}"))),
        }
    }

    /// Sends a diagnostics report, compressed with gzip, and returns the name it is kept under
    /// there.
    pub fn send_report(&self, session: &str, report: &[u8]) -> Result<String, ListError> {
        #[derive(Deserialize)]
        struct Stored {
            name: String,
        }
        let failed = |e: ureq::Error| ListError::Failed(e.to_string());
        let mut response = agent(REPORT_TIMEOUT)
            .post(self.at("/api/device-reports").as_str())
            .header("Cookie", format!("{SESSION_COOKIE}={session}"))
            .header("Content-Type", "application/gzip")
            .send(report)
            .map_err(failed)?;
        match response.status().as_u16() {
            201 => Ok(response.body_mut().read_json::<Stored>().map_err(failed)?.name),
            401 => Err(ListError::SignedOut),
            404 => Err(ListError::Failed("the server doesn't take reports yet; it needs a newer compute-agent-server".to_owned())),
            413 => Err(ListError::Failed("the report is larger than the server takes".to_owned())),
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
    fn an_address_as_it_is_typed() {
        let origin = |text| Server::typed(text).map(|server| server.origin());
        assert_eq!(origin(" machines.example.com "), Ok("https://machines.example.com".to_owned()));
        assert_eq!(origin("https://machines.example.com:8443/"), Ok("https://machines.example.com:8443".to_owned()));
        assert_eq!(origin(""), Err("Enter your server's address.".to_owned()));
        assert_eq!(origin("http://machines.example.com"), Err("Sunday only talks to a server over https://.".to_owned()));
        assert_eq!(origin("machines.example.com/dashboard"), Err("Only the server's address: leave out what comes after it.".to_owned()));
        assert!(origin("machines example").is_err());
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
        assert!(machine.terminal().unwrap_err().contains("doesn't offer them"));

        for (login, offered) in [
            (r#"{"state":"enabled","features":["attach"]}"#, Ok(())),
            (r#"{"state":"unavailable","detail":"not on windows"}"#, Err("not on windows")),
        ] {
            let json = format!(r#"{{"clientId":"a1","lastPong":0,"connected":true,"capabilities":{{"docker":{{"state":"x"}},"login":{login}}}}}"#);
            assert_eq!(serde_json::from_str::<Machine>(&json).unwrap().terminal(), offered);
        }

        let json = r#"{"clientId":"a1","lastPong":0,"connected":true,"capabilities":{"login":{"state":"enabled","meta":{"passwordless":["root"]}}}}"#;
        let machine: Machine = serde_json::from_str(json).unwrap();
        assert_eq!([machine.asks_password("root"), machine.asks_password("ada")], [false, true]);
        assert_eq!(machine.sunshine(), None);
    }

    #[test]
    fn a_device_that_only_reports_is_none_to_open() {
        let with = |more: &str| serde_json::from_str::<Machine>(&format!(r#"{{"clientId":"a1","lastPong":0,"connected":true{more}}}"#)).unwrap();
        assert!(with(r#","deviceState":"approved","deviceScope":"reporting""#).only_reports());
        assert!(!with(r#","deviceState":"approved","deviceScope":"full""#).only_reports());
        assert!(!with("").only_reports(), "one from before machines had keys");
    }

    #[test]
    fn a_code_isnt_printed() {
        assert_eq!(format!("{:?}", PairingCode("ABCDE-FGHJK".into())), "PairingCode(…)");
    }

    /// As compute-agent 0.0.60 reports it (internal/app/sunshine.go).
    #[test]
    fn reads_where_sunshine_is() {
        let with = |sunshine: &str| {
            let json = format!(r#"{{"clientId":"a1","lastPong":0,"connected":true,"capabilities":{{"sunshine":{sunshine}}}}}"#);
            serde_json::from_str::<Machine>(&json).unwrap()
        };
        let enabled = with(r#"{"state":"enabled","meta":{"address":"192.168.1.20","port":47989,"hostname":"studio","gamestreamVersion":"7.1.431.-1"}}"#);
        assert_eq!(enabled.sunshine(), Some(Ok(Sunshine { address: "192.168.1.20".into(), port: 47989 })));
        let off = with(r#"{"state":"unavailable","detail":"nothing answers on port 47989"}"#);
        assert_eq!(off.sunshine(), Some(Err("nothing answers on port 47989")));
        assert!(with(r#"{"state":"enabled","meta":{}}"#).sunshine().unwrap().is_err());
    }
}
