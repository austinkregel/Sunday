//! Security keys on USB: FIDO2 keys and older U2F-only ones.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use authenticator::authenticatorservice::{AuthenticatorService, SignArgs};
use authenticator::ctap2::commands::StatusCode;
use authenticator::ctap2::server::{
    AuthenticationExtensionsClientInputs, PublicKeyCredentialDescriptor, Transport, UserVerificationRequirement,
};
use authenticator::errors::{AuthenticatorError, CommandError, HIDError};
use authenticator::statecallback::StateCallback;
use authenticator::{SignResult, StatusUpdate};

/// How often a wait looks for news from the key and for an interruption.
const POLL: Duration = Duration::from_millis(50);

pub struct Request {
    /// The page asking, such as `https://sign-in.example`.
    pub origin: String,
    /// The name the keys were registered under.
    pub relying_party: String,
    pub client_data_hash: [u8; 32],
    /// The credentials that may answer. Never empty.
    pub allowed: Vec<Vec<u8>>,
}

#[derive(Debug)]
pub struct Answer {
    pub credential: Vec<u8>,
    pub authenticator_data: Vec<u8>,
    pub signature: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum KeyError {
    /// Nobody touched a key in time.
    TimedOut,
    Interrupted,
    /// The key that was touched holds none of the allowed credentials.
    NotRegistered,
    /// The key is set to ask for a PIN or fingerprint every time.
    NeedsPin,
    Failed(String),
}

pub trait SecurityKey {
    /// Waits for a key to be plugged in and touched. `touch` is called when a key is
    /// there and waiting for the touch.
    fn sign(
        &mut self,
        request: &Request,
        timeout: Duration,
        interrupt: &AtomicBool,
        touch: &mut dyn FnMut(),
    ) -> Result<Answer, KeyError>;
}

pub struct UsbKeys;

impl SecurityKey for UsbKeys {
    fn sign(
        &mut self,
        request: &Request,
        timeout: Duration,
        interrupt: &AtomicBool,
        touch: &mut dyn FnMut(),
    ) -> Result<Answer, KeyError> {
        let failed = |e: AuthenticatorError| KeyError::Failed(e.to_string());
        let mut service = AuthenticatorService::new().map_err(failed)?;
        service.add_u2f_usb_hid_platform_transports();

        let (status, news) = mpsc::channel();
        let (done, result) = mpsc::channel();
        let callback = StateCallback::new(Box::new(move |r| {
            // Nobody listens any more after an interruption.
            let _ = done.send(r);
        }));
        let arguments = SignArgs {
            client_data_hash: request.client_data_hash,
            origin: request.origin.clone(),
            relying_party_id: request.relying_party.clone(),
            allow_list: request
                .allowed
                .iter()
                .map(|id| PublicKeyCredentialDescriptor { id: id.clone(), transports: vec![Transport::USB] })
                .collect(),
            user_verification_req: UserVerificationRequirement::Discouraged,
            user_presence_req: true,
            extensions: AuthenticationExtensionsClientInputs::default(),
            pin: None,
            use_ctap1_fallback: false,
        };
        // The library's own timeout is only a backstop; `deadline` ends the wait.
        let deadline = Instant::now() + timeout;
        service.sign((timeout * 2).as_millis() as u64, arguments, status, callback).map_err(failed)?;

        let mut needs_pin = false;
        loop {
            while let Ok(update) = news.try_recv() {
                match update {
                    StatusUpdate::PresenceRequired | StatusUpdate::SelectDeviceNotice => touch(),
                    // Dropping the update refuses the PIN, and the request then fails.
                    StatusUpdate::PinUvError(e) => {
                        log::warn!("the key asks for more than a touch: {e:?}");
                        needs_pin = true;
                    }
                    other => log::warn!("unexpected message from the key: {other:?}"),
                }
            }
            match result.try_recv() {
                Ok(Ok(signed)) => return answer(request, signed),
                Ok(Err(_)) if needs_pin => return Err(KeyError::NeedsPin),
                Ok(Err(e)) => return Err(key_error(e)),
                Err(TryRecvError::Disconnected) => {
                    return Err(KeyError::Failed("the key request ended without a result".into()));
                }
                Err(TryRecvError::Empty) => {}
            }
            let stop = if interrupt.load(Ordering::SeqCst) {
                Some(KeyError::Interrupted)
            } else if Instant::now() >= deadline {
                Some(KeyError::TimedOut)
            } else {
                None
            };
            if let Some(reason) = stop {
                service.cancel().map_err(failed)?;
                return Err(reason);
            }
            thread::sleep(POLL);
        }
    }
}

fn answer(request: &Request, signed: SignResult) -> Result<Answer, KeyError> {
    let credential = match (signed.assertion.credentials, request.allowed.as_slice()) {
        (Some(c), _) => c.id,
        // CTAP 2.0 lets a key leave the credential out when only one was allowed.
        (None, [only]) => only.clone(),
        (None, _) => return Err(KeyError::Failed("the key did not say which credential it used".into())),
    };
    Ok(Answer {
        credential,
        authenticator_data: signed.assertion.auth_data.to_vec(),
        signature: signed.assertion.signature,
    })
}

fn key_error(error: AuthenticatorError) -> KeyError {
    match error {
        AuthenticatorError::HIDError(HIDError::Command(CommandError::StatusCode(code, _))) => match code {
            StatusCode::NoCredentials => KeyError::NotRegistered,
            // A key stops blinking by itself after a while.
            StatusCode::ActionTimeout | StatusCode::UserActionTimeout | StatusCode::KeepaliveCancel => KeyError::TimedOut,
            code => KeyError::Failed(format!("the key answered {code:?}")),
        },
        AuthenticatorError::PinError(_) => KeyError::NeedsPin,
        other => KeyError::Failed(other.to_string()),
    }
}
