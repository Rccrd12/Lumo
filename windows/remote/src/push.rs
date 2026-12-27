// A notification for a device: encrypted here for that device alone (RFC 8291),
// so the push service that carries it (Apple's, Google's, Mozilla's or
// Microsoft's, whichever its browser uses) can't read it, and signed with this
// PC's own key (VAPID, RFC 8292), the only one the device's subscription takes.
// The app sends it (src-tauri/src/remote.rs); nothing here goes on the network.

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_128_GCM};
use ring::agreement::{agree_ephemeral, EphemeralPrivateKey, UnparsedPublicKey, ECDH_P256};
use ring::hkdf::{KeyType, Prk, Salt, HKDF_SHA256};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{b64, random};

/// The most a notification says: push services take 4096 bytes, encrypted.
pub const MAX_TEXT: usize = 3000;
/// How long the push service keeps one for a device that is off.
pub const KEEP_SECONDS: u32 = 4 * 60 * 60;

/// Where a device's notifications go, and the keys only that device can read with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    p256dh: String,
    auth: String,
}

/// The push services browsers use. A notification goes nowhere else: a
/// device's page can't point this PC at an address of its choice.
fn is_push_service(host: &str) -> bool {
    host == "fcm.googleapis.com"
        || [".push.apple.com", ".push.services.mozilla.com", ".notify.windows.com"].iter().any(|end| host.ends_with(end))
}

/// The host of an https address with no port and no user name in it.
fn https_host(address: &str) -> Option<&str> {
    let rest = address.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    host.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'.').then_some(host)
}

impl Subscription {
    /// A browser's subscription (PushSubscription.toJSON), when it is one Lumo can use.
    pub fn read(body: &Value) -> Option<Self> {
        let text = |v: &Value, name: &str| v.get(name).and_then(Value::as_str).map(str::to_string);
        let keys = body.get("keys")?;
        let made = Self { endpoint: text(body, "endpoint")?, p256dh: text(keys, "p256dh")?, auth: text(keys, "auth")? };
        let printable = made.endpoint.len() <= 1000 && made.endpoint.bytes().all(|c| c.is_ascii_graphic());
        let key = b64::decode(&made.p256dh)?;
        (printable && is_push_service(https_host(&made.endpoint)?) && key.len() == 65 && key[0] == 4 && b64::decode(&made.auth)?.len() == 16).then_some(made)
    }
}

/// This PC's key for notifications: made once, kept in the Credential Manager.
pub struct Sender {
    pair: EcdsaKeyPair,
}

struct Length(usize);
impl KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn expand<const N: usize>(prk: &Prk, info: &[&[u8]]) -> Option<[u8; N]> {
    let mut out = [0u8; N];
    prk.expand(info, Length(N)).ok()?.fill(&mut out).ok()?;
    Some(out)
}

/// The key and the nonce of one notification (RFC 8291 section 3.4).
fn secrets(shared: &[u8], auth: &[u8], theirs: &[u8], ours: &[u8], salt: &[u8]) -> Option<([u8; 16], [u8; 12])> {
    let ikm: [u8; 32] = expand(&Salt::new(HKDF_SHA256, auth).extract(shared), &[b"WebPush: info\0", theirs, ours])?;
    let prk = Salt::new(HKDF_SHA256, salt).extract(&ikm);
    Some((expand(&prk, &[b"Content-Encoding: aes128gcm\0"])?, expand(&prk, &[b"Content-Encoding: nonce\0"])?))
}

/// One record (RFC 8188): the salt, the record's size, our key, then the text.
fn record(text: &[u8], ours: &[u8], salt: &[u8], key: &[u8; 16], nonce: [u8; 12]) -> Option<Vec<u8>> {
    // 2 ends the last record, and there is only one.
    let mut data = [text, &[2]].concat();
    LessSafeKey::new(UnboundKey::new(&AES_128_GCM, key).ok()?).seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut data).ok()?;
    Some([salt, &4096u32.to_be_bytes(), &[ours.len() as u8], ours, &data].concat())
}

/// `text` encrypted for the device of `to`.
pub fn encrypt(to: &Subscription, text: &str) -> Option<Vec<u8>> {
    if text.len() > MAX_TEXT {
        return None;
    }
    let (theirs, auth) = (b64::decode(&to.p256dh)?, b64::decode(&to.auth)?);
    let private = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).ok()?;
    let ours = private.compute_public_key().ok()?;
    let salt = random::<16>();
    let (key, nonce) = agree_ephemeral(private, &UnparsedPublicKey::new(&ECDH_P256, &theirs), |shared| secrets(shared, &auth, &theirs, ours.as_ref(), &salt)).ok()??;
    record(text.as_bytes(), ours.as_ref(), &salt, &key, nonce)
}

impl Sender {
    /// A new key, to keep.
    pub fn make() -> Option<String> {
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).ok().map(|k| b64::encode(k.as_ref()))
    }

    pub fn open(kept: &str) -> Option<Self> {
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &b64::decode(kept)?, &SystemRandom::new()).ok().map(|pair| Self { pair })
    }

    /// The public half, which a device's browser asks to subscribe with.
    pub fn public(&self) -> String {
        b64::encode(self.pair.public_key().as_ref())
    }

    /// The Authorization header of a notification to `to`: who sends it, for
    /// that push service only, until `now` (in seconds) and half a day. `about` is
    /// where the service can find who wrote the sender: an https address.
    pub fn authorization(&self, to: &Subscription, about: &str, now: u64) -> Option<String> {
        let service = format!("https://{}", https_host(&to.endpoint)?);
        let claims = json!({ "aud": service, "exp": now + 12 * 60 * 60, "sub": about });
        let said = format!("{}.{}", b64::encode(br#"{"typ":"JWT","alg":"ES256"}"#), b64::encode(claims.to_string().as_bytes()));
        let signature = self.pair.sign(&SystemRandom::new(), said.as_bytes()).ok()?;
        Some(format!("vapid t={said}.{}, k={}", b64::encode(signature.as_ref()), self.public()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 8291, section 5 and appendix A.
    const SHARED: &str = "kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
    const THEIRS: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const OURS: &str = "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
    const SALT: &str = "DGv6ra1nlYgDCS1FRnbzlw";

    #[test]
    fn a_notification_is_encrypted_as_the_standard_does() {
        let d = |t: &str| b64::decode(t).unwrap();
        let (key, nonce) = secrets(&d(SHARED), &d(AUTH), &d(THEIRS), &d(OURS), &d(SALT)).unwrap();
        assert_eq!(b64::encode(&key), "oIhVW04MRdy2XN9CiKLxTg");
        assert_eq!(b64::encode(&nonce), "4h_95klXJ5E_qnoN");
        let sent = record(b"When I grow up, I want to be a watermelon", &d(OURS), &d(SALT), &key, nonce).unwrap();
        assert_eq!(b64::encode(&sent), "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN");
    }

    fn to(endpoint: &str) -> Value {
        json!({ "endpoint": endpoint, "expirationTime": null, "keys": { "p256dh": THEIRS, "auth": AUTH } })
    }

    #[test]
    fn only_a_browsers_push_service_is_written_to() {
        for fine in ["https://web.push.apple.com/QGx", "https://fcm.googleapis.com/fcm/send/a:b", "https://updates.push.services.mozilla.com/wpush/v2/x", "https://wns2-par02p.notify.windows.com/w/?token=x"] {
            assert!(Subscription::read(&to(fine)).is_some(), "{fine}");
        }
        for other in [
            "http://web.push.apple.com/x", "https://192.168.1.1/x", "https://evil.com/x", "https://push.apple.com.evil.com/x", "https://evil.com#.push.apple.com",
            "https://evil.com?.push.apple.com", "https://a@web.push.apple.com/x", "https://web.push.apple.com:22/x", "https://web.push.apple.com/a b", "",
        ] {
            assert!(Subscription::read(&to(other)).is_none(), "{other}");
        }
        let mut short = to("https://web.push.apple.com/QGx");
        short["keys"]["auth"] = json!("AAAA");
        assert!(Subscription::read(&short).is_none());
    }

    #[test]
    fn each_notification_is_new_and_none_too_long() {
        let to = Subscription::read(&to("https://web.push.apple.com/QGx")).unwrap();
        let (a, b) = (encrypt(&to, "hello").unwrap(), encrypt(&to, "hello").unwrap());
        assert_ne!(a, b);
        // Salt, size, our key and its length, the text, its end and its seal.
        assert_eq!(a.len(), 16 + 4 + 1 + 65 + 5 + 1 + 16);
        assert!(encrypt(&to, &"a".repeat(MAX_TEXT)).unwrap().len() <= 4096);
        assert!(encrypt(&to, &"a".repeat(MAX_TEXT + 1)).is_none());
    }

    #[test]
    fn it_is_signed_for_one_push_service() {
        let kept = Sender::make().unwrap();
        let sender = Sender::open(&kept).unwrap();
        assert_eq!(b64::decode(&sender.public()).unwrap().len(), 65);
        let to = Subscription::read(&to("https://web.push.apple.com/QGx")).unwrap();
        let header = sender.authorization(&to, "https://example.com", 1000).unwrap();
        let (token, key) = header.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        assert_eq!(key, sender.public());
        let parts: Vec<&str> = token.split('.').collect();
        let claims: Value = serde_json::from_slice(&b64::decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims, json!({ "aud": "https://web.push.apple.com", "exp": 1000 + 43200, "sub": "https://example.com" }));
        let public = b64::decode(key).unwrap();
        ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, public)
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &b64::decode(parts[2]).unwrap()).unwrap();
        assert!(Sender::open("nope").is_none());
    }
}
