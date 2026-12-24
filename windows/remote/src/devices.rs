// The devices that may come in: each one's name, the fingerprint of the token
// it holds, and what it asked for (notifications, a passkey). Kept in one file
// sealed with a key from the Windows Credential Manager, so nothing of it is
// readable on disk and no other program can add a device to it.

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::digest::{digest, SHA256};
use serde::{Deserialize, Serialize};

use crate::{hex, passkey::Passkey, push::Subscription, random, same_secret};

/// The most devices kept.
pub const MAX_DEVICES: usize = 20;
/// A device not used for this long has to be connected again.
const FORGET_AFTER_MS: u64 = 180 * 24 * 60 * 60 * 1000;
/// How often a device's last use is written down.
const NOTE_EVERY_MS: u64 = 10 * 60 * 1000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    /// The SHA-256 of its token: the token itself is only on the device.
    token: String,
    /// Connected over HTTPS (Tailscale): its token is good only there, and
    /// one given on the home network only on the home network.
    pub secure: bool,
    pub added: u64,
    pub used: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<Subscription>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passkey: Option<Passkey>,
}

#[derive(Default)]
pub struct Devices {
    list: Vec<Device>,
}

fn fingerprint(token: &str) -> String {
    hex(digest(&SHA256, token.as_bytes()).as_ref())
}

/// A name as it is shown: one line, short.
fn clean_name(name: &str) -> String {
    let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let line: String = line.chars().filter(|c| !c.is_control()).take(40).collect();
    if line.is_empty() { "Device".into() } else { line }
}

impl Devices {
    pub fn list(&self) -> &[Device] {
        &self.list
    }

    pub fn get(&self, id: &str) -> Option<&Device> {
        self.list.iter().find(|d| d.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Device> {
        self.list.iter_mut().find(|d| d.id == id)
    }

    /// A device just connected: what it will come back with. Two of the same
    /// name are told apart by a number.
    pub fn add(&mut self, name: &str, secure: bool, now: u64) -> (String, String) {
        let base = clean_name(name);
        let taken = |n: &str| self.list.iter().any(|d| d.name == n);
        let name = if taken(&base) { (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap_or(base) } else { base };
        let (id, token) = (hex(&random::<8>()), hex(&random::<32>()));
        if self.list.len() >= MAX_DEVICES {
            // The one unused the longest makes room.
            if let Some(oldest) = self.list.iter().min_by_key(|d| d.used).map(|d| d.id.clone()) {
                self.remove(&oldest);
            }
        }
        self.list.push(Device { id: id.clone(), name, token: fingerprint(&token), secure, added: now, used: now, push: None, passkey: None });
        (id, token)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|d| d.id != id);
        self.list.len() != before
    }

    /// The device that holds `token`, reached over HTTPS or not.
    pub fn by_token(&self, token: &str, secure: bool, now: u64) -> Option<&Device> {
        if token.len() != 64 {
            return None;
        }
        let print = fingerprint(token);
        self.list.iter().find(|d| same_secret(&d.token, &print) && d.secure == secure && now.saturating_sub(d.used) < FORGET_AFTER_MS)
    }

    /// The device was used now; true when that is worth writing down.
    pub fn used(&mut self, id: &str, now: u64) -> bool {
        let Some(d) = self.get_mut(id) else { return false };
        let note = now.saturating_sub(d.used) >= NOTE_EVERY_MS;
        if note {
            d.used = now;
        }
        note
    }

    /// The list as its file holds it, sealed with `key`.
    pub fn seal(&self, key: &[u8; 32]) -> Vec<u8> {
        let nonce = random::<NONCE_LEN>();
        let mut data = serde_json::to_vec(&self.list).unwrap_or_default();
        let cipher = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("a key of 32 bytes"));
        cipher.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut data).expect("a short list");
        [&nonce[..], &data].concat()
    }

    /// The list in a sealed file; None when it was not sealed with `key`, or was changed since.
    pub fn open(sealed: &[u8], key: &[u8; 32]) -> Option<Self> {
        let (nonce, data) = sealed.split_at_checked(NONCE_LEN)?;
        let mut data = data.to_vec();
        let cipher = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
        let plain = cipher.open_in_place(Nonce::try_assume_unique_for_key(nonce).ok()?, Aad::empty(), &mut data).ok()?;
        Some(Self { list: serde_json::from_slice(plain).ok()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_comes_back_with_its_token() {
        let mut all = Devices::default();
        let (id, token) = all.add("  iPhone \n di Ada ", false, 1000);
        assert_eq!(all.get(&id).unwrap().name, "iPhone di Ada");
        assert_eq!(all.by_token(&token, false, 2000).unwrap().id, id);
        assert!(all.by_token(&"0".repeat(64), false, 2000).is_none());
        assert!(all.by_token("", false, 2000).is_none());
        // A token given over HTTPS never travels in clear, and the other way round.
        assert!(all.by_token(&token, true, 2000).is_none());
        // Nor after half a year unused.
        assert!(all.by_token(&token, false, 1000 + FORGET_AFTER_MS).is_none());
        assert!(all.remove(&id) && !all.remove(&id));
        assert!(all.by_token(&token, false, 2000).is_none());
    }

    #[test]
    fn two_of_the_same_name_are_told_apart_and_the_list_stays_short() {
        let mut all = Devices::default();
        let (first, _) = all.add("iPad", false, 1);
        all.add("iPad", false, 2);
        all.add("", false, 3);
        assert_eq!(all.list().iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["iPad", "iPad 2", "Device"]);
        for i in 0..MAX_DEVICES as u64 {
            all.add("x", false, 10 + i);
        }
        assert_eq!(all.list().len(), MAX_DEVICES);
        assert!(all.get(&first).is_none());
    }

    #[test]
    fn the_file_opens_only_with_its_key_and_unchanged() {
        let key = random::<32>();
        let mut all = Devices::default();
        let (id, token) = all.add("iPhone", true, 5);
        let sealed = all.seal(&key);
        assert!(!sealed.windows(6).any(|w| w == b"iPhone"));
        let back = Devices::open(&sealed, &key).unwrap();
        assert_eq!(back.by_token(&token, true, 6).unwrap().id, id);
        assert!(Devices::open(&sealed, &random::<32>()).is_none());
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(Devices::open(&changed, &key).is_none());
        assert!(Devices::open(&sealed[..5], &key).is_none());
    }

    #[test]
    fn its_last_use_is_written_now_and_then() {
        let mut all = Devices::default();
        let (id, _) = all.add("iPhone", false, 0);
        assert!(!all.used(&id, 1000));
        assert!(all.used(&id, NOTE_EVERY_MS));
        assert!(!all.used(&id, NOTE_EVERY_MS + 1));
        assert!(!all.used("nobody", 0));
    }
}
