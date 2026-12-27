//! A photo attached to the chat is read by Mantissa while its question is typed.
//!
//! Mistral 5 Nano's image encoder runs on the processor and takes 10 to 60
//! seconds a photo, which the answer waited for after Send. Mantissa (2.2.0)
//! reads the pictures it is told of ahead (`POST /api/pictures`, its
//! serve/read_ahead.py) and finds them read when their question brings the same
//! bytes. The chat says which pictures wait in the attachments
//! (src/core/photos-ahead.ts); here the new ones go to Mantissa and the ones
//! taken out are dropped, which ends their reading and frees its memory.
//!
//! Only to a Mantissa on this computer, where nothing leaves the PC before the
//! user sends it, and only to one that says it reads ahead (`/health`
//! `read_ahead`): one with its encoder on the card, or an older one, is told
//! nothing. Mantissa is never started for this. Nothing here can fail a
//! question: a picture not read ahead is read when it is sent, as before.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use reqwest::Url;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::settings::Settings;
use crate::{mantissa, net};

/// A picture Mantissa was told of: the file, the name Lumo gave it and where that Mantissa answers.
#[derive(Clone, Debug, PartialEq)]
struct Told {
    path: String,
    id: String,
    base: Url,
}

struct Waiting {
    /// The pictures in the attachments.
    paths: Vec<String>,
    /// The ones Mantissa was told of and wasn't told to drop.
    told: Vec<Told>,
}

static WAITING: Mutex<Waiting> = Mutex::new(Waiting { paths: Vec::new(), told: Vec::new() });
/// One conversation with Mantissa at a time: a picture is dropped after it was told, never before.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static NEXT: AtomicU32 = AtomicU32::new(1);

impl Waiting {
    /// The pictures in the attachments now. `sent`: the ones there before went
    /// with their question, which finds them read or being read: not dropped.
    fn set(&mut self, paths: Vec<String>, sent: bool) {
        if sent {
            self.told.clear();
        }
        self.paths = paths;
    }

    /// The pictures taken out of the attachments since: no longer told.
    fn taken_out(&mut self) -> Vec<Told> {
        let (stay, gone) = std::mem::take(&mut self.told).into_iter().partition(|t| self.paths.contains(&t.path));
        self.told = stay;
        gone
    }

    /// The first picture Mantissa at `base` doesn't know of, now told: its name with it.
    fn tell_next(&mut self, base: &Url) -> Option<Told> {
        let path = self.paths.iter().find(|p| !self.told.iter().any(|t| t.path == **p))?.clone();
        let id = format!("lumo-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let told = Told { path, id, base: base.clone() };
        self.told.push(told.clone());
        Some(told)
    }

    fn any_new(&self) -> bool {
        self.paths.iter().any(|p| !self.told.iter().any(|t| t.path == *p))
    }
}

fn waiting<R>(f: impl FnOnce(&mut Waiting) -> R) -> R {
    f(&mut WAITING.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What the chat's attachments hold now (`Waiting::set`), said to Mantissa in the background.
pub fn set(app: &AppHandle, paths: Vec<String>, sent: bool) {
    waiting(|w| w.set(paths, sent));
    again(app);
}

/// Says to Mantissa what it doesn't know yet: the attachments changed, or it just started.
pub fn again(app: &AppHandle) {
    if waiting(|w| w.any_new() || !w.told.is_empty()) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let settings = app.state::<crate::Shared>().settings.lock().unwrap().clone();
            tell(&settings).await;
        });
    }
}

async fn tell(settings: &Settings) {
    let _one = ONE.lock().await;
    drop_gone(settings).await;
    if !waiting(|w| w.any_new()) {
        return;
    }
    let Some(base) = mantissa::reads_ahead(settings).await else { return };
    while let Some(picture) = waiting(|w| w.tell_next(&base)) {
        let path = picture.path.clone();
        let url = tauri::async_runtime::spawn_blocking(move || crate::openai_compat::picture_url(&path)).await.ok().flatten();
        // (one its question can't bring either: too big, or gone)
        if let Some(url) = url {
            post(settings, &base, &json!({ "id": picture.id, "url": url })).await;
        }
        // (taken out while it was on its way)
        drop_gone(settings).await;
    }
}

async fn drop_gone(settings: &Settings) {
    for gone in waiting(Waiting::taken_out) {
        post(settings, &gone.base, &json!({ "drop": [gone.id] })).await;
    }
}

async fn post(settings: &Settings, base: &Url, body: &Value) {
    let Ok(client) = net::client(base, Duration::from_secs(10)) else { return };
    let key = mantissa::key(settings);
    let request = client.post(net::join(base, "api/pictures")).header("authorization", crate::local_chat::bearer(key.as_deref())).json(body);
    match request.send().await {
        Ok(reply) if reply.status().is_success() => mantissa::touch(),
        Ok(reply) => crate::log::line(format!("[mantissa] a photo isn't read ahead: {}", reply.status())),
        Err(e) => crate::log::line(format!("[mantissa] a photo isn't read ahead: {}", e.without_url())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_string()).collect()
    }

    fn told(w: &mut Waiting, base: &Url) -> Vec<String> {
        std::iter::from_fn(|| w.tell_next(base).map(|t| t.path)).collect()
    }

    #[test]
    fn a_picture_is_told_once_and_dropped_when_taken_out() {
        let base = Url::parse("http://127.0.0.1:8080").unwrap();
        let mut w = Waiting { paths: Vec::new(), told: Vec::new() };
        w.set(paths(&["a.png", "b.jpg"]), false);
        assert!(w.any_new());
        assert_eq!(told(&mut w, &base), ["a.png", "b.jpg"]);
        assert!(!w.any_new() && w.taken_out().is_empty());
        let id = w.told[0].id.clone();
        assert_ne!(id, w.told[1].id);

        w.set(paths(&["b.jpg", "c.png"]), false);
        assert_eq!(w.taken_out().into_iter().map(|t| t.id).collect::<Vec<_>>(), [id]);
        assert!(w.taken_out().is_empty(), "dropped once");
        assert_eq!(told(&mut w, &base), ["c.png"]);
    }

    #[test]
    fn a_picture_sent_is_not_dropped() {
        let base = Url::parse("http://127.0.0.1:8080").unwrap();
        let mut w = Waiting { paths: Vec::new(), told: Vec::new() };
        w.set(paths(&["a.png"]), false);
        assert_eq!(told(&mut w, &base), ["a.png"]);
        w.set(Vec::new(), true);
        assert!(w.taken_out().is_empty() && !w.any_new());
        // Back with an edit: told again, under another name (Mantissa has it read).
        w.set(paths(&["a.png"]), false);
        assert_eq!(told(&mut w, &base), ["a.png"]);
    }
}
