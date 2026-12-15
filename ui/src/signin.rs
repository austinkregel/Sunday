//! Signing in to compute-agent-server with a touch on a security key.
//!
//! compute-agent-server hands sign-in to its identity provider (aut.hair). Sunday
//! makes the requests a browser would: open the server's sign-in address, follow it to
//! the provider's login page, have the key sign the provider's challenge, and follow
//! the way back, which ends with the server's session cookie. The provider has to list
//! the server as a trusted app; otherwise it stops at a consent screen.

use std::fmt;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use ureq::http::Response;
use ureq::{Agent, Body};
use url::Url;

use crate::account::Known;
use crate::key::{Answer, KeyError, Request, SecurityKey};
use crate::known;
use crate::server::{self, SESSION_COOKIE, Server};

const TIMEOUT: Duration = Duration::from_secs(15);
/// As many as browsers allow.
const MAX_REDIRECTS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The provider's challenge is here; no key is known to be plugged in.
    InsertKey,
    TouchKey,
    /// The key has answered.
    Checking,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SignInError {
    /// No answer, or a gateway answering for a server that is down.
    Unreachable { host: String, reason: String },
    Key(KeyError),
    /// The provider does not accept the email as typed.
    Email(String),
    /// The provider refused the key's answer.
    Declined(String),
    /// The account may not use this server.
    NoAccess,
    /// The provider asks for consent on a page only a browser can show.
    NotTrusted,
    /// Anything the sign-in steps do not expect.
    Unexpected(String),
}

impl fmt::Display for SignInError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            SignInError::Unreachable { host, reason } => write!(f, "Can't reach {host}: {reason}."),
            SignInError::Key(KeyError::TimedOut) => write!(f, "The key was not touched in time."),
            SignInError::Key(KeyError::Interrupted) => write!(f, "Sign-in was stopped."),
            SignInError::Key(KeyError::NotRegistered) => write!(f, "This key isn't set up for this account."),
            SignInError::Key(KeyError::NeedsPin) => {
                write!(f, "This key asks for a PIN every time, and Sunday signs in with a touch only. Use another key.")
            }
            SignInError::Key(KeyError::Failed(reason)) => write!(f, "The key didn't work: {reason}."),
            SignInError::Email(reason) => write!(f, "{reason}"),
            SignInError::Declined(reason) => write!(f, "{reason}"),
            SignInError::NoAccess => write!(f, "This account doesn't have access to your Sunday server."),
            SignInError::NotTrusted => {
                write!(f, "Your Sunday server isn't a trusted app yet. An administrator has to trust it first.")
            }
            SignInError::Unexpected(reason) => write!(f, "Sign-in went wrong: {reason}."),
        }
    }
}

#[derive(Deserialize)]
struct Challenge {
    options: Options,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    challenge: String,
    rp_id: String,
    allow_credentials: Vec<Credential>,
    user_verification: Option<String>,
    timeout: u64,
}

#[derive(Deserialize)]
struct Credential {
    id: String,
}

/// What the key signs, through its hash. The provider checks every field.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientData<'a> {
    r#type: &'static str,
    challenge: &'a str,
    origin: &'a str,
    cross_origin: bool,
}

/// `challenge` is in the form it was given in, base64 for addresses.
pub fn client_data(challenge: &str, origin: &str) -> String {
    let data = ClientData { r#type: "webauthn.get", challenge, origin, cross_origin: false };
    serde_json::to_string(&data).expect("plain strings")
}

#[derive(Debug, PartialEq, Eq)]
pub struct SignedIn {
    /// The server's session cookie.
    pub session: String,
    /// What recognises the key again without the server, if its kind allows that.
    pub key: Option<Known>,
}

/// Signs in with a touch.
pub fn sign_in(
    server: &Server,
    email: &str,
    key: &mut dyn SecurityKey,
    interrupt: &AtomicBool,
    progress: &mut dyn FnMut(Step),
) -> Result<SignedIn, SignInError> {
    // A fresh cookie jar each time: the provider's own session must not outlive this
    // sign-in, or the next one would not need a touch.
    let agent = server::agent(TIMEOUT);

    let login_page = open(&agent, &server.at("/auth/login"))?;
    if login_page.status != 200 || login_page.url.path() != "/login" {
        return Err(SignInError::Unexpected(format!("expected the login page, got {login_page}")));
    }
    let provider = login_page.url;
    let origin = provider.origin().ascii_serialization();

    let options = challenge(&agent, &provider, email)?;
    let client_data = client_data(&options.challenge, &origin);
    let request = key_request(&options, &provider, &origin, &client_data)?;

    progress(Step::InsertKey);
    let answer = key
        .sign(&request, Duration::from_millis(options.timeout), interrupt, &mut || progress(Step::TouchKey))
        .map_err(SignInError::Key)?;
    progress(Step::Checking);

    let next = send_answer(&agent, &provider, &client_data, &answer)?;
    let end = open(&agent, &next)?;
    if end.status == 403 {
        return Err(SignInError::NoAccess);
    }
    if end.url.origin() == provider.origin() && end.url.path() == "/oauth/authorize" && end.status == 200 {
        return Err(SignInError::NotTrusted);
    }
    let session = agent.cookie_jar_lock().get(server.host(), "/", SESSION_COOKIE).map(|c| c.value().to_owned());
    match session {
        Some(session) if end.status == 200 && end.url.origin().ascii_serialization() == server.origin() => {
            Ok(SignedIn { session, key: known::remember(&request, &answer) })
        }
        _ => Err(SignInError::Unexpected(format!("expected to be signed in, got {end}"))),
    }
}

/// Whether a server is one that Sunday can sign in to: its sign-in leads to a login page.
pub fn check(server: &Server) -> Result<(), SignInError> {
    let page = open(&server::agent(TIMEOUT), &server.at("/auth/login"))?;
    if page.status != 200 || page.url.path() != "/login" {
        return Err(SignInError::Unexpected(format!("expected the login page, got {page}")));
    }
    Ok(())
}

struct Page {
    url: Url,
    status: u16,
}

/// Where a request ended up, without the query: it can hold codes.
fn at(url: &Url) -> String {
    format!("{}{}", url.origin().ascii_serialization(), url.path())
}

impl fmt::Display for Page {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} from {}", self.status, at(&self.url))
    }
}

/// Opens a page, following the way through other pages to it as a browser does.
fn open(agent: &Agent, url: &Url) -> Result<Page, SignInError> {
    let mut url = url.clone();
    for _ in 0..MAX_REDIRECTS {
        let response = reached(&url, agent.get(url.as_str()).call())?;
        let status = response.status().as_u16();
        if !matches!(status, 301 | 302 | 303 | 307 | 308) {
            return Ok(Page { url, status });
        }
        let unusable = || SignInError::Unexpected(format!("{} points nowhere", at(&url)));
        let next = response.headers().get("location").and_then(|l| l.to_str().ok()).ok_or_else(unusable)?;
        let next = url.join(next).map_err(|_| unusable())?;
        if !server::is_secure(&next) {
            return Err(SignInError::Unexpected(format!("{} points to {}, which is not secure", at(&url), at(&next))));
        }
        url = next;
    }
    Err(SignInError::Unexpected(format!("too many redirects, the last to {}", at(&url))))
}

/// Sorts "could not get an answer" from answers.
fn reached(url: &Url, result: Result<Response<Body>, ureq::Error>) -> Result<Response<Body>, SignInError> {
    let failed = |reason: String| SignInError::Unreachable { host: url.host_str().unwrap_or_default().to_owned(), reason };
    let response = result.map_err(|e| failed(e.to_string()))?;
    match response.status().as_u16() {
        code @ 502..=504 => Err(failed(format!("the server answered {code}"))),
        _ => Ok(response),
    }
}

fn challenge(agent: &Agent, provider: &Url, email: &str) -> Result<Options, SignInError> {
    let mut url = provider.join("/passkeys/login/options").expect("a path on the provider");
    url.query_pairs_mut().append_pair("email", email);
    let mut response = reached(&url, agent.get(url.as_str()).header("Accept", "application/json").call())?;
    match response.status().as_u16() {
        200 => response
            .body_mut()
            .read_json::<Challenge>()
            .map(|c| c.options)
            .map_err(|e| SignInError::Unexpected(format!("the key challenge can't be read: {e}"))),
        422 => Err(SignInError::Email(message(&mut response))),
        code => Err(SignInError::Unexpected(format!("asking for a key challenge got {code}"))),
    }
}

/// The checks a browser makes before it lets a page use a key.
fn key_request(options: &Options, provider: &Url, origin: &str, client_data: &str) -> Result<Request, SignInError> {
    let host = provider.host_str().expect("an opened page has a host");
    let rp = &options.rp_id;
    let parent_domain = rp.contains('.') && host.ends_with(&format!(".{rp}"));
    if host != rp && !parent_domain {
        return Err(SignInError::Unexpected(format!("{host} asked for a key that belongs to {rp}")));
    }
    if options.user_verification.as_deref() == Some("required") {
        return Err(SignInError::Key(KeyError::NeedsPin));
    }
    if options.allow_credentials.is_empty() {
        return Err(SignInError::Unexpected("the key challenge names no keys".into()));
    }
    let allowed = options
        .allow_credentials
        .iter()
        .map(|c| BASE64.decode(&c.id))
        .collect::<Result<_, _>>()
        .map_err(|e| SignInError::Unexpected(format!("the key challenge can't be read: {e}")))?;
    Ok(Request {
        origin: origin.to_owned(),
        relying_party: rp.clone(),
        client_data_hash: Sha256::digest(client_data).into(),
        allowed,
    })
}

/// Hands the key's answer to the provider, which says where to go next.
fn send_answer(agent: &Agent, provider: &Url, client_data: &str, answer: &Answer) -> Result<Url, SignInError> {
    #[derive(Deserialize)]
    struct Accepted {
        redirect: String,
    }
    let token = agent
        .cookie_jar_lock()
        .iter()
        .find(|c| c.name() == "XSRF-TOKEN")
        .map(|c| percent_decode_str(c.value()).decode_utf8_lossy().into_owned())
        .ok_or_else(|| SignInError::Unexpected("the login page set no XSRF-TOKEN cookie".into()))?;
    let id = BASE64.encode(&answer.credential);
    let body = json!({ "credential": {
        "id": id,
        "rawId": id,
        "type": "public-key",
        "response": {
            "clientDataJSON": BASE64.encode(client_data),
            "authenticatorData": BASE64.encode(&answer.authenticator_data),
            "signature": BASE64.encode(&answer.signature),
            "userHandle": null,
        },
        "clientExtensionResults": {},
    }});
    let url = provider.join("/passkeys/login").expect("a path on the provider");
    let sent = agent.post(url.as_str()).header("Accept", "application/json").header("X-XSRF-TOKEN", token).send_json(body);
    let mut response = reached(&url, sent)?;
    match response.status().as_u16() {
        200 => {
            let accepted: Accepted = response
                .body_mut()
                .read_json()
                .map_err(|e| SignInError::Unexpected(format!("the sign-in answer can't be read: {e}")))?;
            provider
                .join(&accepted.redirect)
                .map_err(|e| SignInError::Unexpected(format!("the sign-in answer points nowhere: {e}")))
        }
        422 => Err(SignInError::Declined(message(&mut response))),
        code => Err(SignInError::Unexpected(format!("sending the key's answer got {code}"))),
    }
}

/// The sentence in a refusal.
fn message(response: &mut Response<Body>) -> String {
    #[derive(Deserialize)]
    struct Refusal {
        message: String,
    }
    match response.body_mut().read_json::<Refusal>() {
        Ok(refusal) => refusal.message,
        Err(e) => format!("Refused, with a reason that can't be read: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(rp_id: &str) -> Options {
        Options {
            challenge: "abc".into(),
            rp_id: rp_id.into(),
            allow_credentials: vec![Credential { id: "AQID".into() }],
            user_verification: Some("discouraged".into()),
            timeout: 60_000,
        }
    }

    fn request(options: &Options, provider: &str) -> Result<Request, SignInError> {
        let provider = Url::parse(provider).unwrap();
        key_request(options, &provider, &provider.origin().ascii_serialization(), "{}")
    }

    /// A key answers for a name, so a page may only ask for its own.
    #[test]
    fn a_page_can_only_use_its_own_keys() {
        for (rp, page, fine) in [
            ("sign-in.example", "https://sign-in.example/login", true),
            ("sign-in.example", "https://a.sign-in.example/login", true),
            ("sign-in.example", "https://evil.example/login", false),
            ("sign-in.example", "https://evilsign-in.example/login", false),
            ("example", "https://sign-in.example/login", false),
            ("a.sign-in.example", "https://sign-in.example/login", false),
        ] {
            assert_eq!(request(&options(rp), page).is_ok(), fine, "{rp} on {page}");
        }
    }

    #[test]
    fn an_empty_list_is_refused() {
        let mut o = options("sign-in.example");
        o.allow_credentials.clear();
        assert!(matches!(request(&o, "https://sign-in.example/login"), Err(SignInError::Unexpected(_))));
    }

    /// The exact form WebAuthn gives: field order matters to nobody, the values do.
    #[test]
    fn what_a_key_signs() {
        assert_eq!(
            client_data("abc", "https://a.example"),
            r#"{"type":"webauthn.get","challenge":"abc","origin":"https://a.example","crossOrigin":false}"#
        );
    }

    /// The whole exchange, against a server that plays both the provider and the
    /// machines' server and checks what each step has to bring along.
    mod exchange {
        use super::*;
        use std::collections::HashMap;
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::Ordering;
        use std::sync::{Arc, Mutex};

        const CHALLENGE: &str = "Y2hhbGxlbmdl";

        struct TestKey {
            asked: Option<[u8; 32]>,
            result: Result<(), KeyError>,
        }

        impl SecurityKey for TestKey {
            fn sign(
                &mut self,
                request: &Request,
                _: Duration,
                interrupt: &AtomicBool,
                touch: &mut dyn FnMut(),
            ) -> Result<Answer, KeyError> {
                assert!(!interrupt.load(Ordering::SeqCst));
                assert_eq!(request.relying_party, "localhost");
                assert_eq!(request.allowed, [vec![1, 2, 3]]);
                self.asked = Some(request.client_data_hash);
                touch();
                match &self.result {
                    Ok(()) => Ok(Answer { credential: vec![1, 2, 3], authenticator_data: vec![4], signature: vec![5] }),
                    Err(KeyError::NotRegistered) => Err(KeyError::NotRegistered),
                    Err(other) => panic!("not used: {other:?}"),
                }
            }
        }

        /// Answers each request with what `respond` makes of "METHOD /path", the cookies
        /// and the body. The response is its status line, headers and body.
        fn serve(respond: impl Fn(&str, &str, &HashMap<String, String>, &str) -> String + Send + 'static) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://localhost:{}", listener.local_addr().unwrap().port());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut reader = BufReader::new(stream.unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 {
                        continue;
                    }
                    let (request, _) = line.rsplit_once(' ').unwrap();
                    let mut headers = HashMap::new();
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).unwrap();
                        let Some((name, value)) = header.trim().split_once(": ") else { break };
                        headers.insert(name.to_lowercase(), value.to_owned());
                    }
                    // aut.hair shows this name in a person's list of sign-ins.
                    let name = format!("Sunday/{} (Linux {})", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH);
                    assert_eq!(headers["user-agent"], name);
                    let length = headers.get("content-length").map_or(0, |l| l.parse().unwrap());
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let cookies = headers.get("cookie").cloned().unwrap_or_default();
                    let answer = respond(request, &cookies, &headers, &String::from_utf8(body).unwrap());
                    reader.into_inner().write_all(answer.as_bytes()).unwrap();
                }
            });
            Server::parse(&address).unwrap()
        }

        fn answer(status: &str, headers: &[&str], body: &str) -> String {
            let headers: String = headers.iter().map(|h| format!("{h}\r\n")).collect();
            format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        }

        /// `end` is what the server answers once the provider has let the person in.
        fn respond(
            signed: Arc<Mutex<String>>,
            end: fn() -> String,
        ) -> impl Fn(&str, &str, &HashMap<String, String>, &str) -> String {
            move |request, cookies, headers, body| match request {
                "GET /auth/login" => answer("302 Found", &["Location: /oauth/authorize?state=1"], ""),
                "GET /oauth/authorize?state=1" if !cookies.contains("provider=in") => {
                    answer("302 Found", &["Location: /login"], "")
                }
                "GET /login" => answer("200 OK", &["Set-Cookie: XSRF-TOKEN=a%3Db; Path=/"], "page"),
                "GET /passkeys/login/options?email=sam%2Bkeys%40example.com" => {
                    let options = json!({ "options": {
                        "challenge": CHALLENGE, "rpId": "localhost", "timeout": 60000, "userVerification": "discouraged",
                        "allowCredentials": [{ "id": "AQID", "type": "public-key" }],
                    }});
                    answer("200 OK", &[], &options.to_string())
                }
                "GET /passkeys/login/options?email=sam" => {
                    answer("422 Unprocessable Content", &[], r#"{"message":"The email must be a valid email address."}"#)
                }
                "POST /passkeys/login" => {
                    assert_eq!(headers["x-xsrf-token"], "a=b");
                    *signed.lock().unwrap() = body.to_owned();
                    let body = r#"{"redirect":"/oauth/authorize?state=1"}"#;
                    answer("200 OK", &["Set-Cookie: provider=in; Path=/"], body)
                }
                "GET /oauth/authorize?state=1" => end(),
                "GET /auth/callback" => {
                    answer("302 Found", &["Location: /", "Set-Cookie: session=the-session; Path=/; HttpOnly"], "")
                }
                "GET /" => answer("200 OK", &[], "dashboard"),
                other => panic!("unexpected request: {other}"),
            }
        }

        fn run(email: &str, key: &mut TestKey, end: fn() -> String) -> (Result<SignedIn, SignInError>, Vec<Step>, String) {
            let signed = Arc::new(Mutex::new(String::new()));
            let server = serve(respond(signed.clone(), end));
            let mut steps = Vec::new();
            let result = sign_in(&server, email, key, &AtomicBool::new(false), &mut |s| steps.push(s));
            let signed = signed.lock().unwrap().clone();
            (result, steps, signed)
        }

        fn let_in() -> String {
            answer("302 Found", &["Location: /auth/callback"], "")
        }

        #[test]
        fn signs_in() {
            let mut key = TestKey { asked: None, result: Ok(()) };
            let (result, steps, signed) = run("sam+keys@example.com", &mut key, let_in);
            // What this key answers with is no signature, so nothing is known of it.
            assert_eq!(result, Ok(SignedIn { session: "the-session".to_owned(), key: None }));
            assert_eq!(steps, [Step::InsertKey, Step::TouchKey, Step::Checking]);

            // What the key signed is what the provider is told it signed.
            let sent: serde_json::Value = serde_json::from_str(&signed).unwrap();
            let response = &sent["credential"]["response"];
            let client_data = BASE64.decode(response["clientDataJSON"].as_str().unwrap()).unwrap();
            assert_eq!(key.asked, Some(Sha256::digest(&client_data).into()));
            let client_data: serde_json::Value = serde_json::from_slice(&client_data).unwrap();
            assert_eq!(client_data["challenge"], CHALLENGE);
            assert_eq!(sent["credential"]["id"], "AQID");
            assert_eq!(response["authenticatorData"], "BA");
            assert_eq!(response["signature"], "BQ");
        }

        /// Before the address is kept, it has to lead to a sign-in.
        #[test]
        fn a_server_is_checked() {
            let signed = Arc::new(Mutex::new(String::new()));
            assert_eq!(check(&serve(respond(signed, let_in))), Ok(()));
            let other = serve(|_, _, _, _| answer("404 Not Found", &[], "nothing here"));
            assert!(matches!(check(&other), Err(SignInError::Unexpected(why)) if why.contains("expected the login page, got 404")));
            let gone = Server::parse("http://localhost:9").unwrap();
            assert!(matches!(check(&gone), Err(SignInError::Unreachable { .. })));
        }

        #[test]
        fn says_what_stops_it() {
            let unused = || panic!("the provider never lets anybody in here");
            let key = |result| TestKey { asked: None, result };

            let (result, ..) = run("sam", &mut key(Ok(())), unused);
            assert_eq!(result, Err(SignInError::Email("The email must be a valid email address.".into())));

            let (result, _, signed) = run("sam+keys@example.com", &mut key(Err(KeyError::NotRegistered)), unused);
            assert_eq!(result, Err(SignInError::Key(KeyError::NotRegistered)));
            assert_eq!(signed, "", "nothing is sent without an answer from the key");

            let consent = || answer("200 OK", &[], "Allow this app?");
            assert_eq!(run("sam+keys@example.com", &mut key(Ok(())), consent).0, Err(SignInError::NotTrusted));

            let refused = || answer("403 Forbidden", &[], "");
            assert_eq!(run("sam+keys@example.com", &mut key(Ok(())), refused).0, Err(SignInError::NoAccess));

            let insecure = || answer("302 Found", &["Location: http://elsewhere.example/"], "");
            assert!(matches!(run("sam+keys@example.com", &mut key(Ok(())), insecure).0, Err(SignInError::Unexpected(_))));
        }

        #[test]
        fn names_the_host_that_is_down() {
            let server = serve(|_, _, _, _| answer("503 Service Unavailable", &[], ""));
            let mut key = TestKey { asked: None, result: Ok(()) };
            let result = sign_in(&server, "sam@example.com", &mut key, &AtomicBool::new(false), &mut |_| {});
            assert!(matches!(result, Err(SignInError::Unreachable { host, .. }) if host == "localhost"));
        }
    }
}
