//! Blink against a fake cloud and a fake relay on this PC. Nothing here reaches a real host.

use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

// A made-up authority and relay certificate, good only for these tests.
const CA: &[u8] = include_bytes!("../tests/fixtures/blink/ca.pem");
const RELAY_CERT: &[u8] = include_bytes!("../tests/fixtures/blink/relay.pem");
const RELAY_KEY: &[u8] = include_bytes!("../tests/fixtures/blink/relay.key");

fn run<T>(f: impl std::future::Future<Output = T>) -> T {
    tauri::async_runtime::block_on(f)
}

/// Waits, briefly, for something another task does.
fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[derive(Clone, Debug)]
struct Request {
    method: String,
    path: String,
    headers: String,
    body: String,
}

type Rule = Box<dyn Fn(&Request) -> Option<(u16, Vec<u8>)> + Send>;

#[derive(Default)]
struct Cloud {
    seen: Mutex<Vec<Request>>,
    /// Answers that take the place of the usual ones.
    rules: Mutex<Vec<Rule>>,
    tokens: AtomicU64,
}

const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 0xFF, 0xD9];

fn home_screen() -> Value {
    serde_json::json!({
        "networks": [{"id": 111111, "name": "First", "armed": false}, {"id": 222222, "name": "Second", "armed": true}],
        "cameras": [{"id": 333333, "network_id": 111111, "name": "Sample A", "serial": "SERIALCAMERA0001", "status": "done",
            "battery": "low", "enabled": true, "type": "catalina", "thumbnail": "/api/v3/media/thumb.jpg?ts=1798800000&ext="}],
        "owls": [{"id": 444444, "network_id": 222222, "name": "Sample B", "serial": "SERIALMINI000002", "status": "offline",
            "enabled": false, "type": "owl", "thumbnail": "/media/old-style"}],
        "doorbells": []
    })
}

impl Cloud {
    fn answer(&self, r: &Request) -> (u16, Vec<u8>) {
        if let Some(a) = self.rules.lock().unwrap().iter().rev().find_map(|rule| rule(r)) {
            return a;
        }
        let path = r.path.split('?').next().unwrap();
        let json = |v: Value| (200, v.to_string().into_bytes());
        if path == "/oauth/token" {
            let n = self.tokens.fetch_add(1, Ordering::SeqCst) + 1;
            json(serde_json::json!({"access_token": format!("ACCESS-{n}"), "refresh_token": format!("REFRESH-{n}"), "expires_in": 3600}))
        } else if path == "/api/v1/users/tier_info" {
            json(serde_json::json!({"account_id": 987654, "tier": "u001"}))
        } else if path.ends_with("/homescreen") {
            json(home_screen())
        } else if path.ends_with("/media") {
            json(serde_json::json!({"media": [
                {"device_name": "Sample A", "network_id": 111111, "created_at": "2027-01-01T10:00:00+00:00"},
                {"device_name": "Sample A", "network_id": 111111, "created_at": "2027-01-01T09:00:00+00:00"},
                {"device_name": "Sample A", "network_id": 222222, "created_at": "2027-01-01T11:00:00+00:00"}]}))
        } else if path.ends_with("/liveview") {
            json(serde_json::json!({"command_id": 555555, "polling_interval": 1, "liveview_token": "LIVETOKENabcdefghijklm",
                "server": "immis://relay.immedia-semi.com:443/CONNECTION123__IMDS_1?client_id=123456"}))
        } else if path.ends_with("/done/") {
            json(serde_json::json!({}))
        } else if path.contains("/command/") {
            json(serde_json::json!({"status_code": 908, "complete": true, "commands": [{"id": 555555, "state_condition": "running"}]}))
        } else if path.ends_with("/thumbnail") || path.ends_with("/state/arm") || path.ends_with("/state/disarm") {
            json(serde_json::json!({"id": 666666, "network_id": 111111}))
        } else if path.ends_with(".jpg") {
            (200, JPEG.to_vec())
        } else {
            (404, Vec::new())
        }
    }

    fn rule(&self, rule: impl Fn(&Request) -> Option<(u16, Vec<u8>)> + Send + 'static) {
        self.rules.lock().unwrap().push(Box::new(rule));
    }

    /// Every path holding `part` answers with `status`.
    fn refuse(&self, part: &'static str, status: u16) {
        self.rule(move |r| r.path.contains(part).then(|| (status, b"{\"secret\":\"from-blink\"}".to_vec())));
    }

    fn mend(&self) {
        self.rules.lock().unwrap().clear();
    }

    fn count(&self, part: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|r| r.path.contains(part)).count()
    }

    fn total(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    fn last(&self, part: &str) -> Request {
        self.seen.lock().unwrap().iter().rev().find(|r| r.path.contains(part)).cloned().expect(part)
    }

    fn serve(self: &Arc<Self>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let cloud = self.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                let cloud = cloud.clone();
                std::thread::spawn(move || cloud.one(socket));
            }
        });
        at
    }

    fn one(&self, socket: std::net::TcpStream) {
        let mut from = BufReader::new(socket.try_clone().unwrap());
        let mut to = socket;
        loop {
            let mut first = String::new();
            if from.read_line(&mut first).unwrap_or(0) == 0 {
                return;
            }
            let mut parts = first.split(' ');
            let (method, path) = (parts.next().unwrap().to_string(), parts.next().unwrap().to_string());
            let (mut headers, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                from.read_line(&mut line).unwrap();
                let line = line.trim().to_ascii_lowercase();
                if line.is_empty() {
                    break;
                }
                if let Some(n) = line.strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                headers += &line;
                headers.push('\n');
            }
            let mut body = vec![0; length];
            from.read_exact(&mut body).unwrap();
            let request = Request { method, path, headers, body: String::from_utf8_lossy(&body).into_owned() };
            self.seen.lock().unwrap().push(request.clone());
            let (status, body) = self.answer(&request);
            let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nLocation: http://127.0.0.1:1/away\r\n\r\n", body.len());
            if to.write_all(head.as_bytes()).and_then(|_| to.write_all(&body)).is_err() {
                return;
            }
        }
    }
}

#[derive(Default)]
struct Memory(Arc<Mutex<Option<Saved>>>);
impl Vault for Memory {
    fn load(&self) -> Option<Saved> {
        self.0.lock().unwrap().clone()
    }
    fn save(&self, saved: &Saved) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(saved.clone());
        Ok(())
    }
    fn clear(&self) -> Result<(), String> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

struct Rig {
    blink: Arc<Blink>,
    cloud: Arc<Cloud>,
    kept: Arc<Mutex<Option<Saved>>>,
    /// Seconds the fake clock has been moved on.
    clock: Arc<AtomicU64>,
    changes: Arc<AtomicU64>,
}

impl Rig {
    fn later(&self, seconds: u64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }
}

const HARDWARE: &str = "00000000-0000-4000-8000-000000000001";

fn rig_with(relay: std::net::SocketAddr, root: Vec<u8>, signed_in: bool) -> Rig {
    let cloud = Arc::new(Cloud::default());
    let http = cloud.serve();
    let kept = Arc::new(Mutex::new(signed_in.then(|| Saved { refresh: "REFRESH-0".into(), hardware: HARDWARE.into() })));
    let (clock, changes) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let heard = changes.clone();
    let changed = move || {
        heard.fetch_add(1, Ordering::SeqCst);
    };
    let mut blink = Blink::new(Hosts::Fake { http, relay, root }, Box::new(Memory(kept.clone())), Box::new(changed));
    let (start, moved) = (Instant::now(), clock.clone());
    blink.clock = Box::new(move || start + Duration::from_secs(moved.load(Ordering::SeqCst)));
    blink.second = Duration::from_millis(10);
    Rig { blink: Arc::new(blink), cloud, kept, clock, changes }
}

fn rig() -> Rig {
    rig_with("127.0.0.1:1".parse().unwrap(), Vec::new(), true)
}

fn listed_rig() -> (Rig, Cameras) {
    let r = rig();
    let all = run(r.blink.cameras());
    assert_eq!(all.state, "ready", "{:?}", all.trouble);
    (r, all)
}

// ---- Sign-in ----

#[test]
fn pkce_and_state() {
    // RFC 7636, appendix B.
    assert_eq!(challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    let (a, b) = (SignIn::new(HARDWARE.into()).unwrap(), SignIn::new(HARDWARE.into()).unwrap());
    assert!(a.verifier.0.len() == 43 && a.state.0.len() == 43);
    assert!(a.verifier != b.verifier && a.state != b.state && a.verifier != a.state);
    let url = a.url();
    let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!((url.scheme(), url.host_str(), url.path()), ("https", Some("api.oauth.blink.com"), "/oauth/v2/authorize"));
    assert_eq!((q["code_challenge"].as_str(), q["code_challenge_method"].as_str()), (challenge_of(&a.verifier.0).as_str(), "S256"));
    assert_eq!((q["state"].as_str(), q["redirect_uri"].as_str(), q["response_type"].as_str()), (a.state.0.as_str(), REDIRECT, "code"));
    assert!(!url.as_str().contains(&a.verifier.0), "the verifier stays here");
    let h = new_hardware().unwrap();
    assert_eq!((h.len(), &h[14..15]), (36, "4"));
}

#[test]
fn a_code_only_from_the_exact_redirect_with_the_right_state() {
    let state = Secret("s1".into());
    let at = |u: &str| step(&Url::parse(u).unwrap(), &state);
    assert_eq!(at("immedia-blink://applinks.blink.com/signin/callback?code=C&state=s1"), Step::Code(Secret("C".into())));
    for no in [
        "immedia-blink://applinks.blink.com/signin/callback?code=C",
        "immedia-blink://applinks.blink.com/signin/callback?code=C&state=other",
        "immedia-blink://applinks.blink.com/signin/callback?state=s1",
        "immedia-blink://applinks.blink.com/signin/callback?code=&state=s1",
        "immedia-blink://applinks.blink.com/signin/callback?code=C&code=D&state=s1",
        "immedia-blink://applinks.blink.com/signin/callback?code=C&state=s1&state=s1",
        "immedia-blink://applinks.blink.com/signin/callback?code=C&state=s1#x",
        "immedia-blink://applinks.blink.com/signin/callbackx?code=C&state=s1",
        "immedia-blink://applinks.blink.com/signin/callback/x?code=C&state=s1",
        "immedia-blink://evil.example/signin/callback?code=C&state=s1",
        "immedia-blink://applinks.blink.com:8/signin/callback?code=C&state=s1",
        "other://applinks.blink.com/signin/callback?code=C&state=s1",
        "https://applinks.blink.com/signin/callback?code=C&state=s1",
    ] {
        assert_eq!(at(no), Step::Refuse, "{no}");
    }
}

#[test]
fn the_sign_in_window_shows_blinks_sign_in_and_nothing_else() {
    let state = Secret("s".into());
    let at = |u: &str| step(&Url::parse(u).unwrap(), &state);
    assert_eq!(at("https://api.oauth.blink.com/oauth/v2/signin"), Step::Show);
    for no in [
        "http://api.oauth.blink.com/oauth/v2/signin",
        "https://api.oauth.blink.com:8443/",
        "https://api.oauth.blink.com.evil.example/",
        "https://evil.example/?https://api.oauth.blink.com",
        "https://api.oauth.blink.com@evil.example/",
        "https://user@api.oauth.blink.com/",
        "https://blink.com/",
        "data:text/html,x",
        "file:///etc/hosts",
        "about:blank",
    ] {
        assert_eq!(at(no), Step::Refuse, "{no}");
    }
}

#[test]
fn the_sign_in_window_gets_no_commands() {
    assert!(crate::home::may(SIGN_IN_WINDOW).is_err());
    // A remote page gets a command only through a capability that names its window.
    for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities")).unwrap() {
        let v: Value = serde_json::from_slice(&std::fs::read(file.unwrap().path()).unwrap()).unwrap();
        assert!(v.get("remote").is_none());
        for w in v["windows"].as_array().unwrap() {
            let w = w.as_str().unwrap();
            assert!(!SIGN_IN_WINDOW.starts_with(w.trim_end_matches('*')), "{w}");
        }
    }
}

#[test]
fn a_sign_in_keeps_the_refresh_token_and_hardware_id_only() {
    let r = rig_with("127.0.0.1:1".parse().unwrap(), Vec::new(), false);
    assert_eq!(run(r.blink.cameras()).state, "out");
    assert_eq!(r.cloud.total(), 0, "nothing is asked before signing in");
    let sign_in = r.blink.begin_sign_in().unwrap().unwrap();
    assert!(run(r.blink.complete_sign_in(&Secret("wrong".into()), Secret("CODE".into()))).is_err());
    assert_eq!(r.cloud.total(), 0);
    run(r.blink.complete_sign_in(&sign_in.state, Secret("CODE".into()))).unwrap();
    let sent = r.cloud.last("/oauth/token").body;
    for part in ["grant_type=authorization_code", "code=CODE", &format!("code_verifier={}", sign_in.verifier.0), &format!("hardware_id={}", sign_in.hardware)] {
        assert!(sent.contains(part), "{part}");
    }
    assert!(!sent.contains("password"));
    let kept = serde_json::to_value(r.kept.lock().unwrap().clone().unwrap()).unwrap();
    assert_eq!(kept, serde_json::json!({"refresh": "REFRESH-1", "hardware": sign_in.hardware}));
    assert!(run(r.blink.complete_sign_in(&sign_in.state, Secret("CODE".into()))).is_err(), "a code is used once");
    assert_eq!(r.cloud.count("/oauth/token"), 1);
    assert_eq!(run(r.blink.cameras()).state, "ready");
}

// ---- Hosts ----

#[test]
fn hosts_come_from_a_rule_not_from_a_reply() {
    assert_eq!(Hosts::Blink.token(), "https://api.oauth.blink.com/oauth/token");
    assert_eq!(Hosts::Blink.rest("u001").unwrap(), "https://rest-u001.immedia-semi.com");
    for bad in ["", "u001.evil.example", "a/b", "a@b", "U1", "averyveryverylong"] {
        assert!(Hosts::Blink.rest(bad).is_err(), "{bad}");
    }
    let base = "https://rest-u001.immedia-semi.com";
    assert_eq!(own_path(base, "/a/b.jpg?ts=1&ext=").as_deref(), Some("/a/b.jpg?ts=1&ext="));
    assert_eq!(own_path(base, "https://rest-u001.immedia-semi.com/a.jpg").as_deref(), Some("/a.jpg"));
    for bad in ["https://evil.example/a", "https://rest-u001.immedia-semi.com.evil.example/a", "https://rest-u001.immedia-semi.com@evil.example/a",
        "//evil.example/a", "http://rest-u001.immedia-semi.com/a", "a", "/../x", "/a b", "@evil.example/a", "/a\r\nb"] {
        assert_eq!(own_path(base, bad), None, "{bad}");
    }
    let ok = relay_of("immis://relay-1.immedia-semi.com:443/AbC__IMDS_9?client_id=7").unwrap();
    assert_eq!(ok, Relay { host: "relay-1.immedia-semi.com".into(), client: 7, conn: "AbC".into() });
    assert!(relay_of("immis://x.blink.com/AbC__1?client_id=7").is_some());
    for bad in [
        "immis://1.2.3.4:443/a__b?client_id=7",
        "immis://evil.example/a__b?client_id=7",
        "immis://immedia-semi.com.evil.example/a__b?client_id=7",
        "immis://evilimmedia-semi.com/a__b?client_id=7",
        "immis://r.immedia-semi.com:80/a__b?client_id=7",
        "immis://u@r.immedia-semi.com/a__b?client_id=7",
        "rtsp://r.immedia-semi.com/a__b?client_id=7",
        "immis://r.immedia-semi.com/a__b",
        "immis://r.immedia-semi.com/?client_id=7",
    ] {
        assert_eq!(relay_of(bad), None, "{bad}");
    }
}

#[test]
fn a_redirect_is_not_followed() {
    let r = rig();
    r.cloud.refuse("/homescreen", 302);
    assert_eq!(run(r.blink.cameras()).state, "trouble");
    assert_eq!(r.cloud.count("/away"), 0);
}

// ---- The list ----

#[test]
fn the_list_has_names_and_small_numbers_only() {
    let (r, all) = listed_rig();
    let (a, b) = (&all.cameras[0], &all.cameras[1]);
    assert_eq!((all.systems.len(), all.systems[1].name.as_str(), all.systems[1].armed), (2, "Second", true));
    assert_eq!((a.name.as_str(), a.mini, a.online, a.battery_low, a.motion_on), ("Sample A", false, true, Some(true), Some(true)));
    assert_eq!((a.system, a.picture_at), (all.systems[0].id, Some(1_798_800_000)));
    assert_eq!(a.motion_at, unix_of("2027-01-01T10:00:00+00:00"), "not the other system's camera of the same name");
    assert_eq!((b.mini, b.online, b.battery_low, b.motion_at), (true, false, None, None));
    let json = serde_json::to_string(&all).unwrap();
    for secret in ["111111", "222222", "333333", "444444", "987654", "SERIAL", "ACCESS", "REFRESH", "/api/", "u001", HARDWARE] {
        assert!(!json.contains(secret), "{secret} in {json}");
    }
    assert!(all.cameras.iter().all(|c| c.id < 10) && all.systems.iter().all(|s| s.id < 10));
    let ask = r.cloud.last("/homescreen");
    assert_eq!((ask.method.as_str(), ask.path.as_str()), ("GET", "/api/v3/accounts/987654/homescreen"));
    assert!(ask.headers.contains("authorization: bearer access-1"));
    let clips = r.cloud.last("/media?");
    assert!(clips.method == "POST" && clips.path.starts_with("/api/v4/accounts/987654/media?start_time=") && clips.path.ends_with("%2B0000"), "{}", clips.path);
}

#[test]
fn times() {
    assert_eq!(unix_of("1970-01-02T00:00:00Z"), Some(86_400));
    assert_eq!(unix_of("2027-01-01T10:00:00+00:00"), unix_of("2027-01-01T12:30:00.5+0230"));
    assert_eq!(unix_of(&blink_time(1_798_800_123)), Some(1_798_800_123));
    for bad in ["", "yesterday", "2027-01-01", "99999-01-01T00:00:00Z", "é027-01-01T00:00:00Z"] {
        assert_eq!(unix_of(bad), None, "{bad}");
    }
    assert_eq!(picture_time("/x?ts=1798800000123&ext="), Some(1_798_800_000));
    let five = serde_json::json!(5);
    assert_eq!(picture_path("https://h", 1, 2, 3, "owl", &five).unwrap(), "/api/v3/media/accounts/1/networks/2/owl/3/thumbnail/thumbnail.jpg?ts=5&ext=");
    assert_eq!(picture_path("https://h", 1, 2, 3, "../x", &five), None);
    assert_eq!(picture_path("https://h", 1, 2, 3, "owl", &serde_json::json!("/m/t")).as_deref(), Some("/m/t.jpg"));
}

#[test]
fn the_list_is_asked_for_once_a_minute_at_most() {
    let (r, _) = listed_rig();
    let first = r.cloud.total();
    assert_eq!(first, 4, "token, tier, home screen, clips");
    for _ in 0..20 {
        run(r.blink.cameras());
    }
    r.later(59);
    run(r.blink.cameras());
    assert_eq!(r.cloud.total(), first);
    r.later(1);
    run(r.blink.cameras());
    assert_eq!(r.cloud.total(), first + 2, "the token is still good");
    // Nothing happens by itself.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(r.cloud.total(), first + 2);
}

#[test]
fn after_a_failure_it_waits_longer_each_time_and_keeps_the_list() {
    let (r, good) = listed_rig();
    r.cloud.refuse("/homescreen", 500);
    r.later(60);
    let mut asked = 1;
    for minutes in [2, 4, 8, 15, 15] {
        let all = run(r.blink.cameras());
        asked += 1;
        assert_eq!(r.cloud.count("/homescreen"), asked);
        assert_eq!((all.state, &all.cameras), ("trouble", &good.cameras));
        assert!(!all.trouble.unwrap().contains("secret"));
        r.later(minutes * 60 - 1);
        run(r.blink.cameras());
        // A press does not cut the wait short.
        assert!(run(r.blink.snap(good.cameras[0].id)).is_err());
        assert_eq!((r.cloud.count("/homescreen"), r.cloud.count("/thumbnail")), (asked, 0));
        r.later(1);
    }
    r.cloud.mend();
    assert_eq!(run(r.blink.cameras()).state, "ready");
    // Success starts the count again.
    r.cloud.refuse("/homescreen", 500);
    r.later(60);
    run(r.blink.cameras());
    r.later(120);
    let before = r.cloud.count("/homescreen");
    run(r.blink.cameras());
    assert_eq!(r.cloud.count("/homescreen"), before + 1);
}

#[test]
fn an_odd_reply_does_not_empty_the_list() {
    let (r, good) = listed_rig();
    r.cloud.rule(|q| q.path.ends_with("/homescreen").then(|| (200, b"{}".to_vec())));
    r.later(60);
    let all = run(r.blink.cameras());
    assert_eq!((all.state, all.cameras), ("trouble", good.cameras));
}

#[test]
fn a_401_refreshes_once_then_asks_for_a_sign_in() {
    let (r, _) = listed_rig();
    let turned_away = Arc::new(AtomicBool::new(false));
    let once = turned_away.clone();
    r.cloud.rule(move |q| (q.path.ends_with("/homescreen") && !once.swap(true, Ordering::SeqCst)).then(|| (401, Vec::new())));
    r.later(60);
    assert_eq!(run(r.blink.cameras()).state, "ready");
    assert_eq!(r.cloud.count("/oauth/token"), 2);
    assert_eq!(r.kept.lock().unwrap().as_ref().unwrap().refresh, "REFRESH-2", "the new one is kept");
    r.cloud.mend();
    r.cloud.refuse("/homescreen", 401);
    r.later(60);
    let all = run(r.blink.cameras());
    assert_eq!((all.state, all.trouble.as_deref()), ("out", Some(SIGN_IN_AGAIN)));
    assert_eq!(r.cloud.count("/oauth/token"), 3);
    let total = r.cloud.total();
    r.later(3600);
    run(r.blink.cameras());
    assert!(run(r.blink.snap(all.cameras[0].id)).is_err());
    assert_eq!(r.cloud.total(), total);
}

#[test]
fn a_refusal_stops_everything_until_a_press() {
    for status in [403, 406, 429] {
        let (r, good) = listed_rig();
        r.cloud.refuse("/homescreen", status);
        r.later(60);
        let all = run(r.blink.cameras());
        assert_eq!((all.state, all.trouble.as_deref()), ("trouble", Some(BLOCKED)), "{status}");
        let total = r.cloud.total();
        r.later(100_000);
        run(r.blink.cameras());
        assert!(run(r.blink.picture(good.cameras[0].id)).is_err(), "a picture is not a press");
        assert_eq!(r.cloud.total(), total, "{status}");
        r.cloud.mend();
        run(r.blink.arm(good.systems[0].id, true)).unwrap();
        assert!(r.cloud.total() > total);
    }
}

#[test]
fn a_failed_renewal_stops_everything() {
    for (status, state, said) in [(500, "trouble", NO_REFRESH), (429, "trouble", BLOCKED), (400, "out", SIGN_IN_AGAIN), (401, "out", SIGN_IN_AGAIN)] {
        let r = rig();
        r.cloud.refuse("/oauth/token", status);
        let all = run(r.blink.cameras());
        assert_eq!((all.state, all.trouble.as_deref()), (state, Some(said)), "{status}");
        r.later(100_000);
        run(r.blink.cameras());
        assert_eq!(r.cloud.total(), 1, "{status}");
        assert!(r.kept.lock().unwrap().is_some());
        if state == "trouble" {
            r.cloud.mend();
            assert!(r.blink.begin_sign_in().unwrap().is_none(), "pressing sign in tries the saved one again");
            assert_eq!(run(r.blink.cameras()).state, "ready");
        }
    }
}

#[test]
fn errors_and_debug_hold_no_secrets() {
    assert_eq!(format!("{:?} {:?}", Secret("hunter2".into()), Step::Code(Secret("hunter2".into()))), "*** Code(***)");
    let (r, all) = listed_rig();
    r.cloud.refuse("/thumbnail", 500);
    let said = run(r.blink.snap(all.cameras[0].id)).unwrap_err();
    for secret in ["secret", "ACCESS", "REFRESH", "987654", "http", "/network"] {
        assert!(!said.contains(secret), "{said}");
    }
}

// ---- Pictures and commands ----

#[test]
fn a_picture_is_a_jpeg_of_bounded_size_and_asked_for_once() {
    let (r, all) = listed_rig();
    let id = all.cameras[0].id;
    assert_eq!(run(r.blink.picture(id)).unwrap(), JPEG);
    assert_eq!(run(r.blink.picture(id)).unwrap(), JPEG);
    assert_eq!(r.cloud.count("thumb.jpg"), 1);
    assert!(run(r.blink.picture(999)).is_err());
    for bad in [b"<html>".to_vec(), [&[0xFF, 0xD8, 0xFF][..], &vec![0; JPEG_MAX]].concat()] {
        let (r, all) = listed_rig();
        r.cloud.rule(move |q| q.path.contains("thumb.jpg").then(|| (200, bad.clone())));
        assert!(run(r.blink.picture(all.cameras[0].id)).is_err());
    }
}

#[test]
fn a_new_picture_waits_for_blink_and_once_a_minute() {
    let (r, all) = listed_rig();
    let polls = Arc::new(AtomicU64::new(0));
    let p = polls.clone();
    r.cloud.rule(move |q| {
        let done = q.path.contains("/command/666666").then(|| p.fetch_add(1, Ordering::SeqCst) >= 2)?;
        Some((200, serde_json::json!({"status_code": 908, "complete": done}).to_string().into_bytes()))
    });
    let (a, b) = (all.cameras[0].id, all.cameras[1].id);
    run(r.blink.snap(a)).unwrap();
    assert_eq!(polls.load(Ordering::SeqCst), 3);
    assert_eq!(r.cloud.last("/thumbnail").path, "/network/111111/camera/333333/thumbnail");
    assert_eq!(r.cloud.count("/homescreen"), 2, "read again for the new picture");
    let total = r.cloud.total();
    assert!(run(r.blink.snap(a)).unwrap_err().contains("minute"));
    assert_eq!(r.cloud.total(), total);
    run(r.blink.snap(b)).unwrap();
    assert_eq!(r.cloud.last("/owls/").path, "/api/v1/accounts/987654/networks/222222/owls/444444/thumbnail");
    r.later(60);
    run(r.blink.snap(a)).unwrap();
}

#[test]
fn arming() {
    let (r, all) = listed_rig();
    let first = all.systems[0].id;
    let before = r.changes.load(Ordering::SeqCst);
    run(r.blink.arm(first, true)).unwrap();
    assert_eq!(r.cloud.last("/state/").path, "/api/v1/accounts/987654/networks/111111/state/arm");
    assert!(run(r.blink.cameras()).systems[0].armed);
    assert!(r.changes.load(Ordering::SeqCst) > before);
    assert!(run(r.blink.arm(first, false)).is_err(), "not twice within seconds");
    r.later(5);
    run(r.blink.arm(first, false)).unwrap();
    assert!(r.cloud.last("/state/").path.ends_with("/disarm"));
    // A reply with no command in it is not success.
    r.later(5);
    r.cloud.rule(|q| q.path.contains("/state/").then(|| (200, b"{\"code\":307}".to_vec())));
    assert!(run(r.blink.arm(first, true)).is_err());
    assert!(!run(r.blink.cameras()).systems[0].armed);
}

// ---- Hostile video ----

fn ts(n: usize) -> Vec<u8> {
    let mut p = vec![0u8; TS * n];
    p.chunks_mut(TS).for_each(|c| c[0] = 0x47);
    p
}

fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![kind, 0, 0, 0, 1];
    f.extend((payload.len() as u32).to_be_bytes());
    f.extend(payload);
    f
}

#[test]
fn only_whole_transport_stream_packets_pass() {
    let mut carry = Vec::new();
    assert_eq!(ts_packets(&mut carry, b"not video"), b"");
    assert_eq!(ts_packets(&mut carry, &ts(3)), ts(3));
    let whole = ts(2);
    assert_eq!(ts_packets(&mut carry, &whole[..200]), ts(1));
    assert_eq!(carry.len(), 12);
    assert_eq!(ts_packets(&mut carry, &whole[200..]), ts(1));
    assert!(carry.is_empty());
    let mut broken = ts(2);
    broken[TS] = 0;
    assert_eq!(ts_packets(&mut carry, &broken), ts(1));
    assert!(carry.is_empty());
    for _ in 0..1000 {
        ts_packets(&mut carry, &[0x47; 100]);
        assert!(carry.len() < TS);
    }
}

/// What gets through from these bytes, once the reader has given up on them.
fn through(bytes: Vec<u8>) -> Vec<u8> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let into = got.clone();
    let show = move |v: Vec<u8>| {
        into.lock().unwrap().extend(v);
        true
    };
    run(relay_video(std::io::Cursor::new(bytes), Box::new(show), Duration::from_millis(10)));
    let out = got.lock().unwrap().clone();
    out
}

#[test]
fn hostile_frames_end_the_reading() {
    assert_eq!(through(Vec::new()), b"");
    assert_eq!(through(vec![0; 5]), b"", "a short header");
    assert_eq!(through(frame(0, &ts(2))[..50].to_vec()), b"", "a short payload");
    // A huge length ends it at once, and what follows is never read as video.
    for len in [PACKET_MAX as u32 + 1, u32::MAX] {
        let mut bytes = vec![0, 0, 0, 0, 1];
        bytes.extend(len.to_be_bytes());
        bytes.extend(frame(0, &ts(1)));
        assert_eq!(through(bytes), b"");
    }
    let mixed = [frame(0, &ts(1)), frame(0, b""), frame(0x13, b"audio config"), frame(0, b"junk"), frame(0, &ts(1))].concat();
    assert_eq!(through(mixed), ts(2));
    // Endless junk is given up on, by size.
    let junk = [frame(7, &vec![0; PACKET_MAX]).repeat(5), frame(0, &ts(1))].concat();
    assert_eq!(through(junk), b"");
}

#[test]
fn junk_that_never_ends_is_given_up_on_in_time() {
    run(async {
        let (mut relay, reader) = tokio::io::duplex(64);
        let flood = tauri::async_runtime::spawn(async move { while relay.write_all(&frame(9, b"x")).await.is_ok() {} });
        let read = relay_video(reader, Box::new(|_| true), Duration::from_millis(1));
        tokio::time::timeout(Duration::from_secs(5), read).await.expect("it ends");
        let _ = flood.await;
    });
}

// ---- A whole live view ----

#[derive(Default)]
struct Relayed {
    /// What the viewer sent, header first.
    heard: Mutex<Vec<u8>>,
    open: AtomicU64,
    closed: AtomicU64,
    /// Ends the connection from the relay's side.
    hang_up: AtomicBool,
}

/// A relay over TLS that sends video until it is left or told to hang up.
fn relay() -> (std::net::SocketAddr, Arc<Relayed>) {
    let certs: Vec<_> = CertificateDer::pem_slice_iter(RELAY_CERT).map(Result::unwrap).collect();
    let key = PrivateKeyDer::from_pem_slice(RELAY_KEY).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let seen = Arc::new(Relayed::default());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let at = listener.local_addr().unwrap();
    let into = seen.clone();
    tauri::async_runtime::spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        while let Ok((socket, _)) = listener.accept().await {
            let (acceptor, seen) = (acceptor.clone(), into.clone());
            tauri::async_runtime::spawn(async move {
                let Ok(tls) = acceptor.accept(socket).await else { return };
                seen.open.fetch_add(1, Ordering::SeqCst);
                let (mut from, mut to) = tokio::io::split(tls);
                let heard = seen.clone();
                let listening = async move {
                    let mut buf = [0; 512];
                    while let Ok(n @ 1..) = from.read(&mut buf).await {
                        heard.heard.lock().unwrap().extend(&buf[..n]);
                    }
                };
                let sending = async {
                    let video = [frame(0, &ts(2)), frame(0x0A, b""), frame(0, b"not video")].concat();
                    while !seen.hang_up.load(Ordering::SeqCst) && to.write_all(&video).await.is_ok() {
                        let _ = to.flush().await;
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    let _ = to.shutdown().await;
                };
                tokio::select! { _ = listening => {} _ = sending => {} }
                seen.closed.fetch_add(1, Ordering::SeqCst);
            });
        }
    });
    (at, seen)
}

#[derive(Default)]
struct Screen {
    video: Mutex<Vec<u8>>,
    broken: AtomicBool,
    gone: AtomicBool,
    game: AtomicBool,
}

fn viewer(screen: &Arc<Screen>) -> Viewer {
    let (a, b, c) = (screen.clone(), screen.clone(), screen.clone());
    Viewer {
        show: Box::new(move |v| {
            a.video.lock().unwrap().extend(v);
            !a.broken.load(Ordering::SeqCst)
        }),
        gone: Box::new(move || b.gone.load(Ordering::SeqCst)),
        game: Arc::new(move || c.game.load(Ordering::SeqCst)),
    }
}

fn live_rig() -> (Rig, Cameras, Arc<Relayed>) {
    let (at, relayed) = relay();
    let root = CertificateDer::from_pem_slice(CA).unwrap().to_vec();
    let r = rig_with(at, root, true);
    let all = run(r.blink.cameras());
    (r, all, relayed)
}

fn over(r: &Rig) -> bool {
    r.blink.lock().live.is_none()
}

#[test]
fn a_whole_live_view() {
    let (r, all, relayed) = live_rig();
    let screen = Arc::new(Screen::default());
    let id = all.cameras[0].id;
    run(r.blink.watch(id, viewer(&screen))).unwrap();
    assert_eq!(run(r.blink.cameras()).watching, Some(id));
    until("video and two keep-alives", || {
        screen.video.lock().unwrap().len() >= TS * 8 && relayed.heard.lock().unwrap().len() >= 122 + 9 * 2 + 33 * 11 && r.cloud.count("/command/555555") >= 1
    });
    // One at a time.
    assert!(run(r.blink.watch(all.cameras[1].id, viewer(&screen))).unwrap_err().contains("already"));
    assert_eq!(r.cloud.count("/liveview"), 1);
    run(r.blink.stop_live());
    assert!(over(&r));
    assert_eq!(r.cloud.count("/network/111111/command/555555/done/"), 1);
    until("the socket closed", || relayed.closed.load(Ordering::SeqCst) == 1);
    assert_eq!(run(r.blink.cameras()).watching, None);

    let ask = r.cloud.last("/liveview");
    assert_eq!((ask.method.as_str(), ask.path.as_str()), ("POST", "/api/v6/accounts/987654/networks/111111/cameras/333333/liveview"));
    assert_eq!(serde_json::from_str::<Value>(&ask.body).unwrap(), serde_json::json!({"intent": "liveview", "motion_event_start_time": null}));

    let heard = relayed.heard.lock().unwrap().clone();
    let mut header = vec![0, 0, 0, 0x28, 0, 0, 0, 16];
    header.extend(b"SERIALCAMERA0001");
    header.extend([0, 1, 0xE2, 0x40, 1, 8, 0, 0, 0, 64]);
    header.extend(b"LIVETOKENabcdefghijklm");
    header.resize(header.len() + 42, 0);
    header.extend([0, 0, 0, 16]);
    header.extend(b"CONNECTION123\0\0\0");
    header.extend([0, 0, 0, 1]);
    assert_eq!((header.len(), &heard[..122]), (122, &header[..]));
    assert_eq!(&heard[122..131], [0x0A, 0, 0, 0, 1, 0, 0, 0, 0]);
    assert_eq!(&heard[131..140], [0x12, 0, 0, 3, 0xE8, 0, 0, 0, 24]);

    let video = screen.video.lock().unwrap().clone();
    assert!(video.len() % TS == 0 && video.chunks(TS).all(|p| p[0] == 0x47));
}

/// Starts a live view, brings about an ending, and checks Blink was told and the socket closed.
fn ends(name: &str, end: impl FnOnce(&Rig, &Screen, &Relayed)) {
    let (r, all, relayed) = live_rig();
    let screen = Arc::new(Screen::default());
    run(r.blink.watch(all.cameras[0].id, viewer(&screen))).unwrap();
    until("connected", || relayed.open.load(Ordering::SeqCst) == 1);
    end(&r, &screen, &relayed);
    until(name, || over(&r));
    until(name, || relayed.closed.load(Ordering::SeqCst) == 1);
    assert_eq!(r.cloud.count("/done/"), 1, "{name}");
}

#[test]
fn every_ending_tells_blink_and_closes_the_socket() {
    ends("the page stops it", |r, _, _| run(r.blink.stop_live()));
    ends("the window goes", |_, s, _| s.gone.store(true, Ordering::SeqCst));
    ends("the channel fails", |_, s, _| s.broken.store(true, Ordering::SeqCst));
    ends("a game starts", |_, s, _| s.game.store(true, Ordering::SeqCst));
    ends("the time limit", |_, _, _| {});
    ends("the relay hangs up", |_, _, x| x.hang_up.store(true, Ordering::SeqCst));
    ends("sign out", |r, _, _| run(r.blink.sign_out()).unwrap());
    ends("Blink refuses the polling", |r, _, _| r.cloud.refuse("/command/555555", 429));
}

#[test]
fn a_live_view_that_cannot_start_still_tells_blink() {
    // A certificate nobody vouches for, and a server that isn't Blink's.
    for (trusted, server) in [(false, None), (true, Some("immis://10.0.0.1:443/a__b?client_id=1"))] {
        let (at, relayed) = relay();
        let root = if trusted { CertificateDer::from_pem_slice(CA).unwrap().to_vec() } else { Vec::new() };
        let r = rig_with(at, root, true);
        let all = run(r.blink.cameras());
        if let Some(server) = server {
            r.cloud.rule(move |q| {
                let reply = serde_json::json!({"command_id": 555555, "server": server, "liveview_token": "t"});
                q.path.ends_with("/liveview").then(|| (200, reply.to_string().into_bytes()))
            });
        }
        assert!(run(r.blink.watch(all.cameras[0].id, viewer(&Arc::default()))).is_err());
        until("over", || over(&r));
        assert_eq!(r.cloud.count("/done/"), 1);
        assert!(relayed.heard.lock().unwrap().is_empty(), "nothing is sent to it");
    }
}

#[test]
fn no_live_view_during_a_game() {
    let (r, all, _) = live_rig();
    let screen = Arc::new(Screen::default());
    screen.game.store(true, Ordering::SeqCst);
    assert!(run(r.blink.watch(all.cameras[0].id, viewer(&screen))).is_err());
    assert_eq!(r.cloud.count("/liveview"), 0);
}

// ---- Sign out, and the build ----

#[test]
fn sign_out_forgets_everything() {
    let (r, all) = listed_rig();
    run(r.blink.picture(all.cameras[0].id)).unwrap();
    let _ = r.blink.begin_sign_in();
    run(r.blink.sign_out()).unwrap();
    assert!(r.kept.lock().unwrap().is_none());
    {
        let s = r.blink.lock();
        assert!(s.saved.is_none() && s.access.is_none() && s.sign_in.is_none() && s.live.is_none());
        assert!(s.cameras.is_empty() && s.systems.is_empty() && s.pictures.is_empty() && s.ids.is_empty() && s.snapped.is_empty());
    }
    let total = r.cloud.total();
    let after = run(r.blink.cameras());
    assert_eq!((after.state, after.cameras.len(), after.trouble), ("out", 0, None));
    assert!(run(r.blink.picture(all.cameras[0].id)).is_err());
    assert_eq!(r.cloud.total(), total);
}

#[test]
fn a_reply_that_comes_after_sign_out_is_dropped() {
    let r = rig();
    r.cloud.rule(|q| {
        std::thread::sleep(Duration::from_millis(if q.path.ends_with("/oauth/token") { 300 } else { 0 }));
        None
    });
    let blink = r.blink.clone();
    let asking = tauri::async_runtime::spawn(async move { blink.cameras().await });
    until("asked", || r.cloud.total() == 1);
    run(r.blink.sign_out()).unwrap();
    run(asking).unwrap();
    assert!(r.kept.lock().unwrap().is_none() && r.blink.lock().access.is_none());
    assert_eq!(r.cloud.total(), 1);
}

#[test]
fn the_policy_gains_only_blob_video() {
    let mut config: tauri::Config = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let before = serde_json::to_value(&config.app.security.csp).unwrap();
    assert!(before.get("media-src").is_none(), "a build without the feature has no such line");
    allow_video(&mut config);
    let mut after = serde_json::to_value(&config.app.security.csp).unwrap();
    assert_eq!(after.as_object_mut().unwrap().remove("media-src"), Some("'self' blob:".into()));
    assert_eq!(after, before);
}
