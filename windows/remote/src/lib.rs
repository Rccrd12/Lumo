// Lumo from your other devices (Settings → Other devices): the small web
// server this PC runs while the user has it on, for a phone, a tablet or
// another computer. It serves one page (windows/remote.html) and a short API,
// over plain HTTP on the home network, or behind `tailscale serve`, which
// gives it an HTTPS address only the user's own devices reach.
//
// Who gets in:
//   - only a caller on the home network or on the user's tailnet (access.rs),
//     by an address that is this PC's (a site on the web can't reach it
//     through the user's browser);
//   - only a device connected with the one-time number Settings shows
//     (pairing.rs), which then holds a random token of its own (devices.rs).
//
// Nothing here knows the app: it is driven by the app (src-tauri/src/remote.rs)
// through `App`, so all of it runs against a real socket in the tests, on any
// system.

pub mod access;
pub mod b64;
pub mod devices;
pub mod http;
pub mod pairing;
pub mod passkey;
pub mod push;
pub mod server;
pub mod tailscale;
#[cfg(test)]
mod server_tests;

pub use server::{App, Refusal, Rights, Server};

/// Milliseconds since 1970, as JavaScript counts them.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// `N` random bytes from the system.
pub fn random<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    // It fails only if Windows has no randomness to give: nothing safe can be made then.
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut out).expect("the system gives no randomness");
    out
}

/// `bytes` in lowercase hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Whether two secrets are the same, in a time that says nothing of where they differ.
pub fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
