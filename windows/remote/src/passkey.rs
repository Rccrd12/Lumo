// "Confirm before allowing": the device's own Face ID, fingerprint or Windows
// Hello, asked through a passkey (WebAuthn) kept on that device. The page asks
// the device to sign a challenge this server made for one decision on one
// request; the signature is checked here, with the public key the device gave
// when it was set up. Browsers offer it only over HTTPS.

use ring::digest::{digest, SHA256};
use ring::signature::{UnparsedPublicKey, VerificationAlgorithm, ECDSA_P256_SHA256_ASN1, RSA_PKCS1_2048_8192_SHA256};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{access::host_name, b64};

/// A device's passkey: its name for the browser, and its public key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Passkey {
    /// The credential's id, as the browser writes it.
    pub id: String,
    /// The public key in its DER envelope (SubjectPublicKeyInfo), in base64.
    key: String,
}

/// "User present" and "user verified" in the authenticator's flags: the face,
/// the finger or the PIN was really checked.
const PRESENT_AND_VERIFIED: u8 = 0x01 | 0x04;

/// One value of a DER envelope: its tag, what it holds, and what follows.
fn der(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = data.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let (bytes, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
        if bytes.is_empty() || bytes.len() > 3 {
            return None;
        }
        (bytes.iter().fold(0, |n, b| (n << 8) | usize::from(*b)), rest)
    };
    let (value, after) = rest.split_at_checked(length)?;
    Some((tag, value, after))
}

const OID_EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const OID_P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const OID_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

/// How a public key in its envelope checks a signature, and the key itself:
/// ES256 (iPhone, Android, Mac) or RS256 (some Windows Hello), nothing else.
fn read_key(spki: &[u8]) -> Option<(&'static dyn VerificationAlgorithm, &[u8])> {
    let (0x30, outer, _) = der(spki)? else { return None };
    let (0x30, about, rest) = der(outer)? else { return None };
    let (0x06, kind, more) = der(about)? else { return None };
    let (0x03, bits, _) = der(rest)? else { return None };
    let (0, key) = bits.split_first().map(|(unused, key)| (*unused, key))? else { return None };
    if kind == OID_RSA {
        return Some((&RSA_PKCS1_2048_8192_SHA256, key));
    }
    let (0x06, curve, _) = der(more)? else { return None };
    (kind == OID_EC && curve == OID_P256 && key.len() == 65 && key[0] == 4).then_some((&ECDSA_P256_SHA256_ASN1 as &dyn VerificationAlgorithm, key))
}

/// What the browser says it did (clientDataJSON): the right thing, for this
/// challenge, on this server's own page.
fn is_for(client: &[u8], kind: &str, challenge: &str, host: &str) -> bool {
    let Ok(said) = serde_json::from_slice::<Value>(client) else { return false };
    let text = |name: &str| said.get(name).and_then(Value::as_str).unwrap_or("");
    text("type") == kind
        && text("challenge") == challenge
        && text("origin").eq_ignore_ascii_case(&format!("https://{host}"))
        && said.get("crossOrigin").and_then(Value::as_bool) != Some(true)
}

fn bytes(body: &Value, name: &str) -> Option<Vec<u8>> {
    b64::decode(body.get(name)?.as_str()?)
}

impl Passkey {
    /// A passkey the device just made for `challenge`: None when it is not one
    /// this server can check later.
    pub fn from_new(body: &Value, challenge: &str, host: &str) -> Option<Self> {
        let id = body.get("id")?.as_str().filter(|id| id.len() <= 1400 && b64::decode(id).is_some())?;
        let key = body.get("key")?.as_str().filter(|k| k.len() <= 2000)?;
        read_key(&b64::decode(key)?)?;
        is_for(&bytes(body, "client")?, "webauthn.create", challenge, host).then(|| Self { id: id.to_string(), key: key.to_string() })
    }

    /// Whether the device confirmed `challenge` with this passkey, its user's
    /// face, finger or PIN checked.
    pub fn confirms(&self, body: &Value, challenge: &str, host: &str) -> bool {
        self.check(body, challenge, host).is_some()
    }

    fn check(&self, body: &Value, challenge: &str, host: &str) -> Option<()> {
        let (client, about, signature) = (bytes(body, "client")?, bytes(body, "authenticator")?, bytes(body, "signature")?);
        if body.get("id")?.as_str()? != self.id || !is_for(&client, "webauthn.get", challenge, host) {
            return None;
        }
        // Whose page it was signed for, and what the device checked.
        if about.len() < 37 || about[..32] != *digest(&SHA256, host_name(host).as_bytes()).as_ref() || about[32] & PRESENT_AND_VERIFIED != PRESENT_AND_VERIFIED {
            return None;
        }
        let spki = b64::decode(&self.key)?;
        let (how, key) = read_key(&spki)?;
        let signed = [&about[..], digest(&SHA256, &client).as_ref()].concat();
        UnparsedPublicKey::new(how, key).verify(&signed, &signature).ok()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
    use serde_json::json;

    const HOST: &str = "pc.tail1234.ts.net:8443";

    /// A device's authenticator, for the tests.
    pub struct Authenticator(EcdsaKeyPair);

    impl Authenticator {
        pub fn new() -> Self {
            let rng = SystemRandom::new();
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
            Self(EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng).unwrap())
        }

        fn client(kind: &str, challenge: &str, origin: &str) -> String {
            b64::encode(json!({ "type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false }).to_string().as_bytes())
        }

        pub fn made(&self, challenge: &str, host: &str) -> Value {
            let mut spki = vec![0x30, 0x59, 0x30, 0x13, 0x06, 0x07];
            spki.extend(OID_EC);
            spki.extend([0x06, 0x08]);
            spki.extend(OID_P256);
            spki.extend([0x03, 0x42, 0x00]);
            spki.extend(self.0.public_key().as_ref());
            json!({ "id": "AQID", "key": b64::encode(&spki), "client": Self::client("webauthn.create", challenge, &format!("https://{host}")) })
        }

        pub fn signed(&self, challenge: &str, host: &str, flags: u8) -> Value {
            let client = Self::client("webauthn.get", challenge, &format!("https://{host}"));
            let mut about = digest(&SHA256, host_name(host).as_bytes()).as_ref().to_vec();
            about.extend([flags, 0, 0, 0, 0]);
            let all = [&about[..], digest(&SHA256, &b64::decode(&client).unwrap()).as_ref()].concat();
            let signature = self.0.sign(&SystemRandom::new(), &all).unwrap();
            json!({ "id": "AQID", "client": client, "authenticator": b64::encode(&about), "signature": b64::encode(signature.as_ref()) })
        }
    }

    #[test]
    fn a_confirmation_is_good_for_its_own_challenge_only() {
        let device = Authenticator::new();
        let key = Passkey::from_new(&device.made("c1", HOST), "c1", HOST).unwrap();
        assert!(key.confirms(&device.signed("c2", HOST, 5), "c2", HOST));
        assert!(!key.confirms(&device.signed("c2", HOST, 5), "c3", HOST));
        // On another site's page.
        assert!(!key.confirms(&device.signed("c2", "evil.com", 5), "c2", HOST));
        // The user only touched the device: their face was not checked.
        assert!(!key.confirms(&device.signed("c2", HOST, 1), "c2", HOST));
        // Another device's key.
        assert!(!key.confirms(&Authenticator::new().signed("c2", HOST, 5), "c2", HOST));
        let mut other = device.signed("c2", HOST, 5);
        other["id"] = json!("BBBB");
        assert!(!key.confirms(&other, "c2", HOST));
        assert!(!key.confirms(&json!({}), "c2", HOST));
    }

    #[test]
    fn a_passkey_is_kept_only_when_it_can_be_checked() {
        let device = Authenticator::new();
        let made = device.made("c1", HOST);
        assert!(Passkey::from_new(&made, "c9", HOST).is_none());
        assert!(Passkey::from_new(&made, "c1", "evil.com").is_none());
        let mut cut = made.clone();
        cut["key"] = json!(b64::encode(&[0x30, 0x59, 0x30]));
        assert!(Passkey::from_new(&cut, "c1", HOST).is_none());
        let mut none = made;
        none["key"] = json!("");
        assert!(Passkey::from_new(&none, "c1", HOST).is_none());
    }

    #[test]
    fn an_rsa_key_is_read_from_its_envelope() {
        // SubjectPublicKeyInfo { rsaEncryption, NULL }, its key a (short) RSAPublicKey.
        let key = [0x30, 0x06, 0x02, 0x01, 0x05, 0x02, 0x01, 0x03];
        let mut about = vec![0x06, 0x09];
        about.extend(OID_RSA);
        about.extend([0x05, 0x00]);
        let mut inner = vec![0x30, about.len() as u8];
        inner.extend(&about);
        inner.extend([0x03, key.len() as u8 + 1, 0x00]);
        inner.extend(key);
        let mut spki = vec![0x30, 0x81, inner.len() as u8];
        spki.extend(&inner);
        assert_eq!(read_key(&spki).unwrap().1, key);
    }
}
