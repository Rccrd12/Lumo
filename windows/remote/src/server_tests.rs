// The whole server on a real socket, with an app made for the tests.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::devices::Devices;
use crate::passkey::tests::Authenticator;
use crate::server::{App, Asked, Frame, Given, Made, Refusal, Rights, Server, Shown, Watched};

const PAGE: &str = r#"<script type="module" src="/assets/remote-1.js"></script><link rel="stylesheet" href="/assets/remote-C_x-9.css">"#;

#[derive(Default)]
struct Fake {
    rights: Mutex<Rights>,
    asked: Mutex<Vec<(String, Value)>>,
    watched: Mutex<Watched>,
    saved: Mutex<u32>,
}

impl App for Fake {
    fn asset(&self, path: &str) -> Option<Vec<u8>> {
        match path {
            "remote.html" => Some(PAGE.as_bytes().to_vec()),
            "assets/remote-1.js" | "remote/sw.js" => Some(path.as_bytes().to_vec()),
            _ => None,
        }
    }
    fn ask<'a>(&'a self, what: &'static str, body: Value) -> Asked<'a> {
        Box::pin(async move {
            self.asked.lock().unwrap().push((what.into(), body.clone()));
            match what {
                "send" if body["text"] == "no" => Err(Refusal::Said("Not now".into())),
                "models" => Err(Refusal::Away),
                _ => Ok(json!({ "did": what })),
            }
        })
    }
    fn file<'a>(&'a self, name: String, bytes: Vec<u8>) -> Asked<'a> {
        Box::pin(async move { Ok(json!({ "file": "f1", "name": name, "size": bytes.len() })) })
    }
    fn screen<'a>(&'a self, chat: String, view: String, after: u64) -> Shown<'a> {
        self.asked.lock().unwrap().push(("screen".into(), json!(view)));
        Box::pin(async move { Frame { about: json!({ "n": after + 1, "chat": chat }), picture: vec![0xFF, 0xD8, 0, 13, 10, 13, 10, 0xD9] } })
    }
    fn alone(&self) -> Value {
        json!({ "keys": { "anthropic": "sk-devices" }, "system": "Be Lumo" })
    }
    fn made<'a>(&'a self, chat: String, file: String) -> Given<'a, Made> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(("made".into(), json!({ "chat": chat, "file": file })));
            let name = match file.as_str() {
                "plot" => "plot.png",
                "page" => "conti di casa.html",
                _ => return Err(Refusal::Said("Gone".into())),
            };
            let path = std::env::temp_dir().join(format!("lumo-made-{}-{file}", std::process::id()));
            std::fs::write(&path, b"<script>0123456789").unwrap();
            Ok(Made { name: name.into(), size: 18, file: std::fs::File::open(path).unwrap() })
        })
    }
    fn picture<'a>(&'a self, url: String, asked: bool) -> Given<'a, Vec<u8>> {
        Box::pin(async move { if asked { Ok(url.into_bytes()) } else { Err(Refusal::Said("Tap first".into())) } })
    }
    fn rights(&self) -> Rights {
        *self.rights.lock().unwrap()
    }
    fn about(&self) -> Value {
        json!({ "pc": "PC-CASA", "lang": "it", "version": "1" })
    }
    fn push_key(&self) -> Option<String> {
        Some("KEY".into())
    }
    fn watched(&self, watched: Watched) {
        *self.watched.lock().unwrap() = watched;
    }
    fn devices_changed(&self) {
        *self.saved.lock().unwrap() += 1;
    }
}

/// Runs a test with sockets and clocks.
fn live(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(test);
}

struct Run {
    server: Arc<Server<Fake>>,
    port: u16,
}

/// Headers `tailscale serve` adds.
const SERVED: &str = "X-Forwarded-For: 100.101.102.103\r\nX-Forwarded-Proto: https\r\nX-Forwarded-Host: pc.tail1.ts.net\r\n";

impl Run {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = Fake { rights: Mutex::new(Rights { answer: true, ..Rights::default() }), ..Fake::default() };
        let server = Arc::new(Server::new(app, Devices::default()));
        tokio::spawn(server.clone().run(listener));
        Self { server, port }
    }

    async fn raw(&self, text: String) -> (u16, String, String) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        s.write_all(text.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        // A letter for each byte: a picture's stay as they are.
        let out = String::from_utf8(out).unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect());
        let (head, body) = out.split_once("\r\n\r\n").unwrap_or(("", ""));
        (head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0), head.to_string(), body.to_string())
    }

    async fn get(&self, path: &str, more: &str) -> (u16, String, String) {
        self.raw(format!("GET {path} HTTP/1.1\r\nHost: localhost:{}\r\n{more}\r\n", self.port)).await
    }

    async fn post(&self, path: &str, more: &str, body: Value) -> (u16, String, Value) {
        let body = body.to_string();
        let origin = if more.contains("X-Forwarded-Host") { "https://pc.tail1.ts.net".into() } else { format!("http://localhost:{}", self.port) };
        let (status, head, said) = self
            .raw(format!("POST {path} HTTP/1.1\r\nHost: localhost:{}\r\nOrigin: {origin}\r\n{more}Content-Length: {}\r\n\r\n{body}", self.port, body.len()))
            .await;
        (status, head, serde_json::from_str(&said).unwrap_or(Value::Null))
    }

    /// Connects a device; the Cookie header it comes back with.
    async fn pair(&self, name: &str, more: &str) -> String {
        let (number, _) = self.server.number(true);
        let (status, head, _) = self.post("/api/pair", more, json!({ "code": number.unwrap().0, "name": name })).await;
        assert_eq!(status, 200);
        let cookie = head.lines().find_map(|l| l.strip_prefix("Set-Cookie: ")).unwrap();
        assert!(cookie.contains("; HttpOnly; SameSite=Strict"));
        assert_eq!(cookie.ends_with("; Secure"), !more.is_empty());
        format!("Cookie: {}\r\n{more}", cookie.split(';').next().unwrap())
    }

    fn asked(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.server.app.asked.lock().unwrap())
    }
}

#[test]
fn an_answers_file_goes_only_to_a_connected_device_and_never_as_a_page() {
    live(async {
        let run = Run::start().await;
        assert_eq!(run.get("/api/made?chat=c1&file=page", "").await.0, 401);
        assert_eq!(run.post("/api/saving", "", json!({ "chat": "c1", "file": "page" })).await.0, 401);
        assert!(run.asked().is_empty(), "nothing is looked for before the device is known");
        let cookie = run.pair("Phone", "").await;
        let (status, head, body) = run.get("/api/made?chat=c1&file=page", &cookie).await;
        assert_eq!((status, body.as_str()), (200, "<script>0123456789"));
        assert!(head.contains("\r\nContent-Type: application/octet-stream\r\n") && head.contains("nosniff") && head.contains("\r\nContent-Length: 18\r\n"), "{head}");
        assert!(run.get("/api/made?chat=c1&file=plot", &cookie).await.1.contains("\r\nContent-Type: image/png\r\n"));
        assert_eq!(run.get("/api/made?chat=c1&file=x", &cookie).await.0, 409);
        assert_eq!(run.get("/api/made?chat=c1", &cookie).await.0, 400);
    });
}

#[test]
fn a_file_is_saved_from_an_address_only_its_device_was_told() {
    live(async {
        let run = Run::start().await;
        let cookie = run.pair("Phone", "").await;
        assert_eq!(run.post("/api/saving", &cookie, json!({ "chat": "c1", "file": "x" })).await.0, 409);
        let (status, _, said) = run.post("/api/saving", &cookie, json!({ "chat": "c1", "file": "page" })).await;
        let to = said["to"].as_str().unwrap().to_string();
        assert_eq!(status, 200);
        assert!(to.starts_with("/save/") && to.ends_with("/conti%20di%20casa.html"), "{to}");
        // What saves it may not have the page's cookie.
        let (status, head, body) = run.get(&to, "").await;
        assert_eq!((status, body.as_str()), (200, "<script>0123456789"));
        assert!(head.contains("\r\nContent-Disposition: attachment; filename=\"conti di casa.html\";") && head.contains("application/octet-stream"), "{head}");
        let key = to.split('/').nth(2).unwrap();
        assert_eq!(run.get(&format!("/save/{}/a.html", &key[1..]), "").await.0, 404);
        assert_eq!(run.get("/save/", "").await.0, 404);
        // The device disconnected: its addresses go with it.
        let id = run.server.devices(|d| d.list()[0].id.clone());
        run.server.forget(&id);
        assert_eq!(run.get(&to, "").await.0, 404);
    });
}

#[test]
fn a_picture_from_the_web_comes_through_the_pc() {
    live(async {
        let run = Run::start().await;
        let ask = |asked: bool| json!({ "url": "https://example.com/a.png", "asked": asked });
        assert_eq!(run.post("/api/picture", "", ask(true)).await.0, 401);
        let cookie = run.pair("Phone", "").await;
        assert_eq!(run.post("/api/picture", &cookie, ask(true)).await.0, 200);
        let (status, _, said) = run.post("/api/picture", &cookie, ask(false)).await;
        assert_eq!((status, &said["text"]), (409, &json!("Tap first")));
        assert_eq!(run.post("/api/picture", &cookie, json!({ "url": "a".repeat(5000) })).await.0, 400);
    });
}

#[test]
fn a_question_is_asked_again_and_a_projects_one_answered_only_where_the_devices_may() {
    live(async {
        let run = Run::start().await;
        let cookie = run.pair("Phone", "").await;
        assert_eq!(run.post("/api/again", &cookie, json!({ "chat": "c1" })).await.0, 400);
        assert_eq!(run.post("/api/again", &cookie, json!({ "chat": "c1", "turn": "2", "text": "Better" })).await.2["did"], "again");
        assert_eq!(run.post("/api/search", &cookie, json!({ "text": "bills" })).await.2["did"], "search");
        assert_eq!(run.post("/api/create", &cookie, json!({ "goal": "New photos" })).await.0, 400);
        assert_eq!(run.post("/api/create", &cookie, json!({ "title": "Site" })).await.2["did"], "create");
        assert_eq!(run.post("/api/mute", &cookie, json!({ "on": true })).await.0, 400);
        assert_eq!(run.post("/api/mute", &cookie, json!({ "of": "c1", "on": true })).await.2["did"], "mute");
        assert_eq!(run.post("/api/usage", &cookie, json!({})).await.2["did"], "usage");
        let pick = json!({ "chat": "orch-a-m-t1", "turn": "m4", "choice": 1 });
        assert_eq!(run.post("/api/choose", &cookie, pick.clone()).await.2["did"], "choose");
        run.server.app.rights.lock().unwrap().answer = false;
        assert_eq!(run.post("/api/choose", &cookie, pick).await.0, 403);
        assert_eq!(run.asked().len(), 6);
    });
}

#[test]
fn the_screen_goes_only_to_a_connected_device() {
    live(async {
        let run = Run::start().await;
        assert_eq!(run.get("/api/screen?chat=c1&after=4", "").await.0, 401);
        let cookie = run.pair("Phone", "").await;
        let (status, head, body) = run.get("/api/screen?chat=c1&after=4", &cookie).await;
        assert_eq!(status, 200);
        assert!(head.contains("\r\nContent-Type: image/jpeg\r\n") && head.contains("\r\nCache-Control: no-store\r\n"));
        assert!(head.contains("\r\nLumo-Frame: {\"chat\":\"c1\",\"n\":5}\r\n") || head.contains("\r\nLumo-Frame: {\"n\":5,\"chat\":\"c1\"}\r\n"), "{head}");
        assert_eq!(body.chars().map(|c| c as u32).collect::<Vec<_>>(), [0xFF, 0xD8, 0, 13, 10, 13, 10, 0xD9]);
        assert_eq!(run.get("/api/screen?after=4", &cookie).await.0, 400);
        // A page's name is its device's: another can't go on in its place. Too long, it has none.
        let other = run.pair("Tablet", "").await;
        for (who, view) in [(&cookie, "abc".into()), (&other, "abc".into()), (&cookie, "x".repeat(41))] {
            assert_eq!(run.get(&format!("/api/screen?chat=c1&view={view}"), who).await.0, 200);
        }
        let views: Vec<Value> = run.asked().into_iter().filter(|(what, _)| what == "screen").map(|(_, view)| view).collect();
        let [none, first, second, long] = &views[..] else { panic!("{views:?}") };
        assert!(none == "" && long == "" && first != second);
        assert!([first, second].iter().all(|v| v.as_str().unwrap().ends_with("/abc")));
        // Only looked at: nothing is asked this way.
        assert_eq!(run.post("/api/screen", &cookie, json!({ "chat": "c1" })).await.0, 404);
    });
}

#[test]
fn a_file_is_taken_only_from_a_connected_device() {
    live(async {
        let run = Run::start().await;
        let send = |more: String, length: usize, body: String| {
            let port = run.port;
            run.raw(format!("POST /api/file?name=my%20photo.jpg HTTP/1.1\r\nHost: localhost:{port}\r\n{more}Content-Length: {length}\r\n\r\n{body}"))
        };
        let own = format!("Origin: http://localhost:{}\r\n", run.port);
        // Refused by its head alone: nothing of the file has come.
        assert_eq!(send(own.clone(), 1000, String::new()).await.0, 401);
        // Even while the whole of it is on its way, the refusal reaches who sends it.
        let whole = "x".repeat(crate::server::MAX_FILE);
        assert_eq!(send(own.clone(), whole.len(), whole).await.0, 401);
        let me = run.pair("Phone", "").await;
        assert_eq!(send(me.clone(), 1000, String::new()).await.0, 403);
        assert_eq!(send(format!("{own}{me}"), crate::server::MAX_FILE + 1, String::new()).await.0, 413);
        // Longer than any other request may be.
        let big = "x".repeat(crate::http::MAX_BODY + 10);
        let (status, _, said) = send(format!("{own}{me}"), big.len(), big.clone()).await;
        assert_eq!(status, 200);
        assert_eq!(serde_json::from_str::<Value>(&said).unwrap(), json!({ "file": "f1", "name": "my photo.jpg", "size": big.len() }));
        assert_eq!(run.post("/api/pair", &me, json!({ "code": big })).await.0, 413);
        // It goes with a message, with or without words; and can be taken back.
        assert_eq!(run.post("/api/send", &me, json!({ "text": " ", "files": [] })).await.0, 400);
        assert_eq!(run.post("/api/send", &me, json!({ "text": "", "files": vec!["f"; 11] })).await.0, 400);
        assert_eq!(run.post("/api/send", &me, json!({ "text": "", "files": ["f1"] })).await.0, 200);
        assert_eq!(run.post("/api/discard", &me, json!({ "file": "f1" })).await.0, 200);
        // The island's own word for a file that came is not one a device can say.
        assert_eq!(run.get("/api/file", &me).await.0, 404);
        assert_eq!(run.asked().iter().map(|(what, _)| what.clone()).collect::<Vec<_>>(), ["send", "discard"]);
    });
}

#[test]
fn a_chat_is_renamed_and_deleted_only_by_its_name() {
    live(async {
        let run = Run::start().await;
        let me = run.pair("Phone", "").await;
        for (path, body) in [("rename", json!({ "chat": "c1" })), ("rename", json!({ "chat": "c1", "title": " " })), ("delete", json!({})), ("delete", json!({ "chat": ["c1"] }))] {
            assert_eq!(run.post(&format!("/api/{path}"), &me, body).await.0, 400, "{path}");
        }
        assert!(run.asked().is_empty());
        assert_eq!(run.post("/api/rename", &me, json!({ "chat": "c1", "title": "Bills" })).await.0, 200);
        assert_eq!(run.post("/api/delete", &me, json!({ "chat": "c1" })).await.0, 200);
        assert_eq!(run.post("/api/pause", &me, json!({ "chat": "" })).await.0, 400);
        assert_eq!(run.post("/api/pause", &me, json!({ "chat": "c1" })).await.0, 200);
        assert_eq!(run.post("/api/resume", &me, json!({ "chat": "c1" })).await.0, 200);
        // The island is away in these tests: what it was asked is what counts.
        assert_eq!(run.get("/api/models?provider=mantissa&model=qwen4%2F35b", &me).await.0, 503);
        assert_eq!(run.asked(), [
            ("rename".to_string(), json!({ "chat": "c1", "title": "Bills" })),
            ("delete".to_string(), json!({ "chat": "c1" })),
            ("pause".to_string(), json!({ "chat": "c1" })),
            ("resume".to_string(), json!({ "chat": "c1" })),
            ("models".to_string(), json!({ "provider": "mantissa", "model": "qwen4/35b", "chat": null })),
        ]);
    });
}

#[test]
fn the_page_is_served_and_nothing_else_of_the_app() {
    live(async {
        let run = Run::start().await;
        let (status, head, body) = run.get("/", "").await;
        assert_eq!((status, body.as_str()), (200, PAGE));
        assert!(head.contains("Content-Security-Policy: default-src 'none'") && head.contains("Cache-Control: no-cache"));
        assert!(head.contains("Content-Type: text/html; charset=utf-8"));
        assert_eq!(run.get("/sw.js", "").await.2, "remote/sw.js");
        // A connected device hears what it is made of now; one that isn't, nothing.
        let iphone = run.pair("iPhone", "").await;
        assert_eq!(serde_json::from_str::<Value>(&run.get("/api/hello", &iphone).await.2).unwrap()["page"], json!(["remote-1.js", "remote-C_x-9.css"]));
        assert!(!run.get("/api/hello", "").await.2.contains("remote-1"));
        assert!(run.get("/assets/remote-1.js", "").await.1.contains("immutable"));
        for other in ["/index.html/x", "/remote.html", "/settings.html", "/assets/../remote.html", "/assets/%2e%2e/remote.html", "/assets/", "/sounds/a.wav"] {
            assert_eq!(run.get(other, "").await.0, 404, "{other}");
        }
        assert_eq!(run.raw(format!("DELETE / HTTP/1.1\r\nHost: localhost:{}\r\n\r\n", run.port)).await.0, 405);
    });
}

#[test]
fn nobody_gets_in_without_the_number() {
    live(async {
        let run = Run::start().await;
        let hello: Value = serde_json::from_str(&run.get("/api/hello", "").await.2).unwrap();
        assert_eq!(hello, json!({ "paired": false, "lang": "it", "secure": false }));
        for path in ["/api/events", "/api/models"] {
            assert_eq!(run.get(path, "").await.0, 401);
            assert_eq!(run.get(path, "Cookie: lumo=0000000000000000000000000000000000000000000000000000000000000000\r\n").await.0, 401);
        }
        for path in ["send", "stop", "pause", "resume", "model", "mode", "keys", "rename", "delete", "decide", "mute", "project", "repos", "create", "usage", "push", "passkey", "leave"] {
            assert_eq!(run.post(&format!("/api/{path}"), "", json!({ "text": "hi" })).await.0, 401, "{path}");
        }
        assert!(run.asked().is_empty());
        // No number on the PC, a wrong one, five wrong ones.
        assert_eq!(run.post("/api/pair", "", json!({ "code": "123456" })).await.2["error"], "none");
        let number = run.server.number(true).0.unwrap().0;
        let wrong = if number == "000000" { "111111" } else { "000000" };
        assert_eq!(run.post("/api/pair", "", json!({ "code": wrong })).await.2, json!({ "error": "wrong", "left": 4 }));
        for _ in 0..4 {
            run.post("/api/pair", "", json!({ "code": wrong })).await;
        }
        assert_eq!(run.post("/api/pair", "", json!({ "code": number })).await.0, 429);
        assert!(run.server.number(false).1);
    });
}

#[test]
fn a_connected_device_asks_until_it_is_disconnected() {
    live(async {
        let run = Run::start().await;
        let iphone = run.pair("iPhone", "").await;
        let hello: Value = serde_json::from_str(&run.get("/api/hello", &iphone).await.2).unwrap();
        assert_eq!((&hello["paired"], &hello["device"], &hello["pc"], &hello["push"]), (&json!(true), &json!("iPhone"), &json!("PC-CASA"), &Value::Null));
        assert_eq!(run.post("/api/send", &iphone, json!({ "text": "hi", "chat": "c1" })).await.2, json!({ "did": "send" }));
        assert_eq!(run.asked(), [("send".to_string(), json!({ "text": "hi", "chat": "c1" }))]);
        assert_eq!(run.post("/api/send", &iphone, json!({ "text": "  " })).await.0, 400);
        assert_eq!(run.post("/api/send", &iphone, json!({ "text": "no" })).await.2, json!({ "error": "said", "text": "Not now" }));
        assert_eq!(run.get("/api/models", &iphone).await.0, 503);
        // Its token opens nothing over the other way in.
        let token = iphone.trim().trim_start_matches("Cookie: lumo=").to_string();
        assert_eq!(run.get("/api/events", &format!("Cookie: __Host-lumo={token}\r\n{SERVED}")).await.0, 401);
        let id = run.server.devices(|d| d.list()[0].id.clone());
        assert!(run.server.forget(&id));
        assert_eq!(run.post("/api/send", &iphone, json!({ "text": "hi" })).await.0, 401);
    });
}

#[test]
fn another_site_changes_nothing() {
    live(async {
        let run = Run::start().await;
        let iphone = run.pair("iPhone", "").await;
        run.asked();
        let body = r#"{"text":"hi"}"#;
        for origin in ["", "Origin: https://evil.com\r\n", "Origin: null\r\n"] {
            let text = format!("POST /api/send HTTP/1.1\r\nHost: localhost:{}\r\n{origin}{iphone}Content-Length: {}\r\n\r\n{body}", run.port, body.len());
            assert_eq!(run.raw(text).await.0, 403);
        }
        // Its own name pointed at this PC.
        assert_eq!(run.raw(format!("GET /api/hello HTTP/1.1\r\nHost: evil.com\r\n{iphone}\r\n")).await.0, 421);
        // A tunnel from the internet to this PC: not a word.
        assert_eq!(run.get("/", "X-Forwarded-For: 8.8.8.8\r\n").await.0, 0);
        assert!(run.asked().is_empty());
    });
}

#[test]
fn an_open_page_gets_everything_then_each_change() {
    live(async {
        let run = Run::start().await;
        let iphone = run.pair("iPhone", "").await;
        let mut s = TcpStream::connect(("127.0.0.1", run.port)).await.unwrap();
        s.write_all(format!("GET /api/events?chat=c1 HTTP/1.1\r\nHost: localhost:{}\r\n{iphone}\r\n", run.port).as_bytes()).await.unwrap();
        let mut got = String::new();
        let mut chunk = [0u8; 4096];
        let mut until = async |s: &mut TcpStream, what: &str| {
            while !got.contains(what) {
                let n = tokio::time::timeout(Duration::from_secs(5), s.read(&mut chunk)).await.expect(what).unwrap();
                assert!(n > 0, "closed before {what}");
                got.push_str(std::str::from_utf8(&chunk[..n]).unwrap());
            }
            std::mem::take(&mut got)
        };
        let first = until(&mut s, "event: whole\ndata: {\"did\":\"snapshot\"}\n\n").await;
        assert!(first.contains("text/event-stream"));
        assert_eq!(*run.server.app.watched.lock().unwrap(), Watched { pages: 1, chats: vec!["c1".into()] });
        run.server.publish("live", "{\"n\":1}", Some("c2"));
        run.server.publish("live", "{\"n\":2}", Some("c1"));
        run.server.publish("home", "{\"n\":3}", None);
        let next = until(&mut s, "event: home\ndata: {\"n\":3}\n\n").await;
        assert!(next.contains("{\"n\":2}") && !next.contains("{\"n\":1}"));
        // The page closes: nobody looks any more.
        drop(s);
        for _ in 0..100 {
            if run.server.app.watched.lock().unwrap().pages == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(*run.server.app.watched.lock().unwrap(), Watched::default());
    });
}

#[test]
fn a_disconnected_devices_page_closes() {
    live(async {
        let run = Run::start().await;
        let iphone = run.pair("iPhone", "").await;
        let server = run.server.clone();
        let closing = tokio::spawn(async move {
            while server.open_now().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            server.forget(&server.open_now()[0]);
        });
        // Read to the end: it comes only because the server closed the stream.
        let (status, _, _) = tokio::time::timeout(Duration::from_secs(5), run.get("/api/events", &iphone)).await.unwrap();
        assert_eq!(status, 200);
        closing.await.unwrap();
    });
}

#[test]
fn a_permission_is_answered_only_as_the_user_lets_it() {
    live(async {
        let run = Run::start().await;
        let iphone = run.pair("iPhone", "").await;
        let allow = json!({ "request": "r1", "decision": "allow" });
        assert_eq!(run.post("/api/decide", &iphone, allow.clone()).await.0, 200);
        let asked = run.asked();
        assert_eq!(asked[0].0, "decide");
        assert_eq!((&asked[0].1["request"], &asked[0].1["decision"], &asked[0].1["device"]), (&json!("r1"), &json!("allow"), &json!("iPhone")));
        assert_eq!(run.post("/api/decide", &iphone, json!({ "request": "r1", "decision": "yes" })).await.0, 400);
        assert_eq!(run.post("/api/decide", &iphone, json!({ "decision": "allow" })).await.0, 400);
        // Confirm on: over plain HTTP there is no Face ID to ask, so only Deny goes.
        run.server.app.rights.lock().unwrap().confirm = true;
        assert_eq!(run.post("/api/decide", &iphone, allow.clone()).await.2["error"], "insecure");
        assert_eq!(run.post("/api/decide", &iphone, json!({ "request": "r1", "decision": "deny" })).await.0, 200);
        *run.server.app.rights.lock().unwrap() = Rights::default();
        assert_eq!(run.post("/api/decide", &iphone, allow).await.2["error"], "answers");
        assert_eq!(run.asked().len(), 1);
    });
}

#[test]
fn with_confirm_on_allow_needs_the_devices_own_yes() {
    live(async {
        let run = Run::start().await;
        let iphone = run.pair("iPhone", SERVED).await;
        run.server.app.rights.lock().unwrap().confirm = true;
        let host = "pc.tail1.ts.net";
        let allow = json!({ "request": "r1", "decision": "allow" });
        assert_eq!(run.post("/api/decide", &iphone, allow.clone()).await.2["error"], "passkey");
        let device = Authenticator::new();
        let step = async |body: Value| run.post("/api/passkey", &iphone, body).await;
        let challenge = |v: &Value| v["challenge"].as_str().unwrap().to_string();
        let first = challenge(&step(json!({ "step": "new" })).await.2);
        let mut made = device.made(&first, host);
        made["step"] = json!("save");
        assert_eq!(step(made.clone()).await.0, 200);
        // Set up once: another can't take its place from the page.
        assert_eq!(step(json!({ "step": "new" })).await.0, 400);
        assert_eq!(step(made).await.0, 400);

        assert_eq!(run.post("/api/decide", &iphone, allow.clone()).await.2["error"], "confirm");
        let ask = json!({ "step": "confirm", "request": "r1", "decision": "allow" });
        let with = |request: &str, decision: &str, proof: Value| json!({ "request": request, "decision": decision, "proof": proof });
        // A yes to one request is not a yes to another, nor to more of the same.
        let c = challenge(&step(ask.clone()).await.2);
        assert_eq!(run.post("/api/decide", &iphone, with("r2", "allow", device.signed(&c, host, 5))).await.0, 428);
        let c = challenge(&step(ask.clone()).await.2);
        assert_eq!(run.post("/api/decide", &iphone, with("r1", "always", device.signed(&c, host, 5))).await.0, 428);
        assert!(run.asked().is_empty());
        let c = challenge(&step(ask).await.2);
        let yes = with("r1", "allow", device.signed(&c, host, 5));
        assert_eq!(run.post("/api/decide", &iphone, yes.clone()).await.0, 200);
        // Nor twice.
        assert_eq!(run.post("/api/decide", &iphone, yes).await.0, 428);
        assert_eq!(run.asked().len(), 1);
    });
}

#[test]
fn a_mode_that_asks_less_needs_what_an_allow_does() {
    live(async {
        let run = Run::start().await;
        let iphone = run.pair("iPhone", SERVED).await;
        let mode = |chat: &str, mode: &str| json!({ "chat": chat, "provider": "claude-code", "mode": mode });
        assert_eq!(run.post("/api/mode", &iphone, json!({ "chat": "c1" })).await.0, 400);
        // A new chat has no name yet.
        assert_eq!(run.post("/api/mode", &iphone, mode("", "auto")).await.2["did"], "mode");
        assert_eq!(run.asked()[0].1, mode("", "auto"));

        // Where a device may not answer, it can only have more asked.
        run.server.app.rights.lock().unwrap().answer = false;
        for less in ["auto", "off", "turbo", "acceptEdits"] {
            assert_eq!(run.post("/api/mode", &iphone, mode("c1", less)).await.2["error"], "modes", "{less}");
        }
        assert_eq!(run.post("/api/mode", &iphone, mode("c1", "plan")).await.0, 200);
        assert_eq!(run.post("/api/mode", &iphone, mode("c1", "default")).await.0, 200);

        // With the device's own yes wanted, one to that mode of that chat.
        *run.server.app.rights.lock().unwrap() = Rights { answer: true, confirm: true, ..Rights::default() };
        let near = run.pair("iPhone", "").await;
        assert_eq!(run.post("/api/mode", &near, mode("c1", "auto")).await.2["error"], "insecure");
        assert_eq!(run.post("/api/mode", &iphone, mode("c1", "auto")).await.2["error"], "passkey");
        let (device, host) = (Authenticator::new(), "pc.tail1.ts.net");
        let step = async |body: Value| run.post("/api/passkey", &iphone, body).await.2["challenge"].as_str().unwrap_or_default().to_string();
        let mut made = device.made(&step(json!({ "step": "new" })).await, host);
        made["step"] = json!("save");
        step(made).await;
        let ask = json!({ "step": "confirm", "request": "c1", "decision": "mode auto" });
        let with = |chat: &str, less: &str, proof: Value| {
            let mut body = mode(chat, less);
            body["proof"] = proof;
            body
        };
        run.asked();
        for (chat, less) in [("c2", "auto"), ("c1", "off")] {
            let c = step(ask.clone()).await;
            assert_eq!(run.post("/api/mode", &iphone, with(chat, less, device.signed(&c, host, 5))).await.2["error"], "confirm");
        }
        assert!(run.asked().is_empty());
        let c = step(ask).await;
        assert_eq!(run.post("/api/mode", &iphone, with("c1", "auto", device.signed(&c, host, 5))).await.0, 200);
        assert_eq!(run.post("/api/mode", &iphone, mode("c1", "plan")).await.0, 200, "asking for more needs none");
    });
}

#[test]
fn notifications_are_only_over_https() {
    live(async {
        let run = Run::start().await;
        let here = run.pair("iPhone", "").await;
        let there = run.pair("iPhone", SERVED).await;
        let key = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
        let on = json!({ "subscription": { "endpoint": "https://web.push.apple.com/Q", "keys": { "p256dh": key, "auth": "BTBZMqHH6r4Tts7J_aSIgg" } } });
        assert_eq!(run.post("/api/push", &here, on.clone()).await.0, 400);
        assert_eq!(run.post("/api/push", &there, json!({ "subscription": { "endpoint": "https://evil.com" } })).await.0, 400);
        assert_eq!(run.post("/api/push", &there, on).await.2, json!({ "on": true }));
        assert_eq!(run.server.devices(|d| d.list().iter().filter(|d| d.push.is_some()).count()), 1);
        let hello: Value = serde_json::from_str(&run.get("/api/hello", &there).await.2).unwrap();
        assert_eq!((&hello["push"], &hello["pushOn"], &hello["device"]), (&json!("KEY"), &json!(true), &json!("iPhone 2")));
        assert_eq!(run.post("/api/push", &there, json!({ "subscription": null })).await.2, json!({ "on": false }));
        assert_eq!(run.post("/api/leave", &there, json!({})).await.0, 200);
        assert_eq!(run.server.devices(|d| d.list().len()), 1);
    });
}

#[test]
fn a_device_keeps_the_chats_only_when_the_user_said_so_and_over_https() {
    live(async {
        let run = Run::start().await;
        let near = run.pair("Phone", "").await;
        let far = run.pair("Phone", SERVED).await;
        let origin = "Origin: https://pc.tail1.ts.net\r\n";
        let merge = json!({ "chat": "c1", "as": "c2", "from": null, "turns": [{ "role": "user", "text": "Hi" }], "more": 1 });
        // Off, as it is until the user turns it on: neither the keys nor the chats, and the page asks nobody but this PC.
        for path in ["/api/keep", "/api/keep?chat=c1"] {
            assert_eq!(run.get(path, &far).await.0, 404, "{path}");
        }
        assert!(!run.get("/", SERVED).await.1.contains("anthropic"));
        assert!(run.asked().is_empty());

        run.server.app.rights.lock().unwrap().alone = true;
        // Over the home's plain HTTP somebody else on it could read the keys: never there.
        for path in ["/api/keep", "/api/keep?chat=c1"] {
            assert_eq!(run.get(path, &near).await.0, 404, "{path}");
        }
        assert_eq!(run.post("/api/merge", &near, merge.clone()).await.0, 404);
        assert!(!run.get("/", "").await.1.contains("anthropic"));
        assert!(run.get("/api/hello", &near).await.2.contains("\"alone\":false"));
        // Nor to who isn't connected.
        assert_eq!(run.get("/api/keep", SERVED).await.0, 401);

        assert!(run.get("/api/hello", &far).await.2.contains("\"alone\":true"));
        assert!(run.get("/", SERVED).await.1.contains("connect-src 'self' https://api.anthropic.com https://generativelanguage.googleapis.com;"));
        let said: Value = serde_json::from_str(&run.get("/api/keep", &far).await.2).unwrap();
        assert_eq!(said, json!({ "did": "keep", "keys": { "anthropic": "sk-devices" }, "system": "Be Lumo" }));
        // One chat comes without the keys.
        assert_eq!(serde_json::from_str::<Value>(&run.get("/api/keep?chat=c1", &far).await.2).unwrap(), json!({ "did": "keep" }));
        run.asked();
        assert_eq!(run.post("/api/merge", &format!("{origin}{far}"), json!({ "chat": "c1", "turns": [] })).await.0, 400);
        assert_eq!(run.post("/api/merge", &far, merge).await.0, 200);
        assert_eq!(run.asked(), [("merge".into(), json!({ "chat": "c1", "as": "c2", "from": null, "turns": [{ "role": "user", "text": "Hi" }], "on": null, "device": "Phone 2" }))]);
    });
}
