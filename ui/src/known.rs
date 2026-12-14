//! Recognising a security key without the server, to unlock the device (docs/decisions.md
//! D30).
//!
//! The server knows the key's public half and never says it. But a signature together with what
//! was signed leaves only a few public keys that it can belong to, and the server has just
//! accepted this one. So Sunday works them out when somebody signs in. To unlock, the same key
//! signs something new, and the signature has to fit one of them. For the others nobody has
//! the private half, so that there are some more of them is no weakness. This works for the
//! keys that practically all security keys make (ES256); with another kind, unlocking is
//! signing in again.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use ecdsa::RecoveryId;
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use p256::ecdsa::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::account::Known;
use crate::key::{Answer, KeyError, Request, SecurityKey};
use crate::signin::{Step, client_data};

/// The flag for a touch in what a key signs (WebAuthn, "authenticator data").
const TOUCHED: u8 = 1;
/// Before it: the hash of the name that the key was registered with.
const FLAGS_AT: usize = 32;

/// The hash of what the key signs: its own data, and the hash of ours.
fn signed(request: &Request, answer: &Answer) -> [u8; 32] {
    Sha256::new().chain_update(&answer.authenticator_data).chain_update(request.client_data_hash).finalize().into()
}

/// What will recognise the key that gave this answer, which the server has accepted.
pub fn remember(request: &Request, answer: &Answer) -> Option<Known> {
    let Ok(signature) = Signature::from_der(&answer.signature) else {
        log::warn!("this key signs in a way that can't be checked on the device; unlocking will need the server");
        return None;
    };
    let hash = signed(request, answer);
    let public: Vec<_> = (0..4)
        .filter_map(RecoveryId::from_byte)
        .filter_map(|id| VerifyingKey::recover_from_prehash(&hash, &signature, id).ok())
        .map(|key| key.to_encoded_point(true).as_bytes().to_vec())
        .collect();
    let known = Known { credential: answer.credential.clone(), relying_party: request.relying_party.clone(), origin: request.origin.clone(), public };
    (!known.public.is_empty()).then_some(known)
}

/// Waits until one of these keys has been touched. Returns it, with the one public key that it
/// turned out to have.
pub fn unlock(keys: &[Known], key: &mut dyn SecurityKey, timeout: Duration, interrupt: &AtomicBool, progress: &mut dyn FnMut(Step)) -> Result<Known, KeyError> {
    let last = keys.last().expect("there is a key to wait for");
    // A request is for the keys of one provider. They can only differ if it has moved.
    let keys: Vec<&Known> = keys.iter().filter(|k| (&k.relying_party, &k.origin) == (&last.relying_party, &last.origin)).collect();
    let mut challenge = [0; 32];
    rustix::rand::getrandom(&mut challenge, rustix::rand::GetRandomFlags::empty()).expect("the kernel has random numbers");
    let request = Request {
        origin: last.origin.clone(),
        relying_party: last.relying_party.clone(),
        client_data_hash: Sha256::digest(client_data(&BASE64.encode(challenge), &last.origin)).into(),
        allowed: keys.iter().map(|k| k.credential.clone()).collect(),
    };
    progress(Step::InsertKey);
    let answer = key.sign(&request, timeout, interrupt, &mut || progress(Step::TouchKey))?;
    progress(Step::Checking);
    check(&keys, &request, &answer)
}

fn check(keys: &[&Known], request: &Request, answer: &Answer) -> Result<Known, KeyError> {
    let wrong = |why: &str| KeyError::Failed(why.to_owned());
    let known = keys.iter().find(|k| k.credential == answer.credential).ok_or(KeyError::NotRegistered)?;
    let data = &answer.authenticator_data;
    if data.get(..FLAGS_AT) != Some(Sha256::digest(&known.relying_party).as_slice()) {
        return Err(wrong("it answered for another name"));
    }
    if data.get(FLAGS_AT).is_none_or(|flags| flags & TOUCHED == 0) {
        return Err(wrong("it answered without a touch"));
    }
    let signature = Signature::from_der(&answer.signature).map_err(|_| wrong("its signature can't be read"))?;
    let hash = signed(request, answer);
    let fits = |public: &&Vec<u8>| VerifyingKey::from_sec1_bytes(public).is_ok_and(|public| public.verify_prehash(&hash, &signature).is_ok());
    let public = known.public.iter().find(fits).ok_or_else(|| wrong("its signature is not that of the key that signed in here"))?;
    Ok(Known { public: vec![public.clone()], ..(*known).clone() })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use p256::ecdsa::SigningKey;
    use p256::ecdsa::signature::hazmat::PrehashSigner;

    /// A key made of software. It answers like a real one, unless it is told to do it wrong.
    pub struct SoftKey {
        pub private: SigningKey,
        pub credential: Vec<u8>,
        pub touched: bool,
        pub name: Option<&'static str>,
    }

    impl SoftKey {
        pub fn new(number: u8) -> SoftKey {
            SoftKey { private: SigningKey::from_slice(&[number; 32]).unwrap(), credential: vec![number; 16], touched: true, name: None }
        }

        pub fn answer(&self, request: &Request) -> Answer {
            let mut data = Sha256::digest(self.name.unwrap_or(&request.relying_party)).to_vec();
            data.push(u8::from(self.touched));
            data.extend([0, 0, 0, 9]);
            let mut answer = Answer { credential: self.credential.clone(), authenticator_data: data, signature: Vec::new() };
            let signature: Signature = self.private.sign_prehash(&signed(request, &answer)).unwrap();
            answer.signature = signature.to_der().as_bytes().to_vec();
            answer
        }
    }

    impl SecurityKey for SoftKey {
        fn sign(&mut self, request: &Request, _: Duration, _: &AtomicBool, touch: &mut dyn FnMut()) -> Result<Answer, KeyError> {
            touch();
            if !request.allowed.contains(&self.credential) {
                return Err(KeyError::NotRegistered);
            }
            Ok(self.answer(request))
        }
    }

    pub fn signed_in_with(key: &SoftKey) -> Known {
        let request = Request {
            origin: "https://sign-in.example".into(),
            relying_party: "sign-in.example".into(),
            client_data_hash: [key.credential[0]; 32],
            allowed: vec![key.credential.clone()],
        };
        remember(&request, &key.answer(&request)).expect("it is an ES256 key")
    }

    fn try_unlock(keys: &[Known], key: &mut SoftKey) -> Result<Known, KeyError> {
        unlock(keys, key, Duration::from_secs(1), &AtomicBool::new(false), &mut |_| {})
    }

    #[test]
    fn the_key_that_signed_in_unlocks() {
        for number in 1..40 {
            let mut key = SoftKey::new(number);
            let known = signed_in_with(&key);
            let real = key.private.verifying_key().to_encoded_point(true).as_bytes().to_vec();
            assert!(known.public.contains(&real));
            let sure = try_unlock(&[known], &mut key).unwrap();
            assert_eq!(sure.public, [real], "now it is known which one it is");
            assert!(try_unlock(&[sure], &mut key).is_ok());
        }
    }

    #[test]
    fn any_of_the_persons_keys_will_do() {
        let (mut one, mut two) = (SoftKey::new(1), SoftKey::new(2));
        let keys = [signed_in_with(&one), signed_in_with(&two)];
        let mut steps = Vec::new();
        assert!(unlock(&keys, &mut one, Duration::from_secs(1), &AtomicBool::new(false), &mut |s| steps.push(s)).is_ok());
        assert_eq!(steps, [Step::InsertKey, Step::TouchKey, Step::Checking]);
        assert!(try_unlock(&keys, &mut two).is_ok());
    }

    #[test]
    fn nothing_else_unlocks() {
        let known = signed_in_with(&SoftKey::new(1));
        assert_eq!(try_unlock(std::slice::from_ref(&known), &mut SoftKey::new(2)), Err(KeyError::NotRegistered));

        let refused = |mut key: SoftKey| match try_unlock(std::slice::from_ref(&known), &mut key) {
            Err(KeyError::Failed(why)) => why,
            other => panic!("{other:?}"),
        };
        let claims = SoftKey { credential: vec![1; 16], ..SoftKey::new(2) };
        assert_eq!(refused(claims), "its signature is not that of the key that signed in here");
        assert_eq!(refused(SoftKey { touched: false, ..SoftKey::new(1) }), "it answered without a touch");
        assert_eq!(refused(SoftKey { name: Some("evil.example"), ..SoftKey::new(1) }), "it answered for another name");
    }

    /// Each lock asks something new, so an answer that somebody has recorded is worth nothing.
    #[test]
    fn an_old_answer_does_not_unlock() {
        struct Recorder(SoftKey, Option<Answer>);
        impl SecurityKey for Recorder {
            fn sign(&mut self, request: &Request, _: Duration, _: &AtomicBool, _: &mut dyn FnMut()) -> Result<Answer, KeyError> {
                let Answer { credential, authenticator_data, signature } = self.1.get_or_insert_with(|| self.0.answer(request));
                Ok(Answer { credential: credential.clone(), authenticator_data: authenticator_data.clone(), signature: signature.clone() })
            }
        }
        let key = SoftKey::new(3);
        let known = [signed_in_with(&key)];
        let mut recorder = Recorder(key, None);
        let mut again = || unlock(&known, &mut recorder, Duration::from_secs(1), &AtomicBool::new(false), &mut |_| {});
        assert!(again().is_ok());
        assert!(matches!(again(), Err(KeyError::Failed(_))));
    }

    #[test]
    fn another_kind_of_key_is_not_guessed_at() {
        let key = SoftKey::new(1);
        let request = Request { origin: String::new(), relying_party: String::new(), client_data_hash: [0; 32], allowed: Vec::new() };
        assert_eq!(remember(&request, &Answer { signature: vec![7; 64], ..key.answer(&request) }), None);
    }
}
