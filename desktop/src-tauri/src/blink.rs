//! Your own Blink cameras, for the home view. Only built with the `unofficial-home` feature: it uses
//! Blink's cloud without Blink's approval (desktop/UNOFFICIAL-HOME.md).
//!
//! What is known of Blink's private API comes from blinkpy (https://github.com/fronzbot/blinkpy,
//! MIT), read as a reference and written again here. Unlike blinkpy, certificates are always
//! checked, the password is only ever typed into Blink's own page, and nothing is retried unasked.
//!
//! The page gets names and small numbers made up here. Blink's ids, serials, addresses and tokens
//! stay in this file, and no error text is built from anything Blink sent.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use reqwest::{Method, Url};
use ring::rand::SecureRandom;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{oneshot, watch};
use tokio_rustls::rustls;

const DOMAIN: &str = "immedia-semi.com";
const SIGN_IN_HOST: &str = "api.oauth.blink.com";
const REDIRECT: &str = "immedia-blink://applinks.blink.com/signin/callback";
// What blinkpy says it is (helpers/constants.py): the iPhone app for the sign-in and tokens.
const BROWSER_AGENT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";
const APP_AGENT: &str = "Blink/2511191620 CFNetwork/3860.200.71 Darwin/25.1.0";
const TIER_AGENT: &str = "27.0ANDROID_28373244";

const CHANGED: &str = "home-cameras-changed";
const SIGN_IN_WINDOW: &str = "blink-sign-in";

/// The list is asked for at most this often.
const LIST_EVERY: Duration = Duration::from_secs(60);
const SNAP_EVERY: Duration = Duration::from_secs(60);
const ARM_EVERY: Duration = Duration::from_secs(5);
/// Minutes to wait after a first, second, third and every later failure.
const WAITS: [u64; 4] = [2, 4, 8, 15];
const JSON_MAX: usize = 4 << 20;
const JPEG_MAX: usize = 5 << 20;
/// How far back the last motion is looked for.
const MOTION_DAYS: u64 = 30;
const CAMERAS_MAX: usize = 64;

// Live view, in seconds (`Blink::second`, which tests shorten).
const LIVE_LONGEST: u32 = 300;
/// Blink can take up to two minutes to wake a camera (blinkpy API.md, "Client guidance").
const FIRST_VIDEO: u32 = 120;
const SILENCE: u32 = 20;
const GAME_EVERY: u32 = 5;
/// The longest packet taken from the relay, and how much that is not video it may send in a row.
const PACKET_MAX: usize = 1 << 20;
const JUNK_MAX: usize = 4 << 20;
const TS: usize = 188;

const SIGN_IN_AGAIN: &str = "Blink ended the sign-in. Sign in again.";
const SIGN_IN_FIRST: &str = "Sign in to Blink first.";
const BLOCKED: &str = "Blink refused this PC's requests, so they have stopped. Wait a while, then press something to try again.";
const NO_REFRESH: &str = "Blink didn't renew the sign-in, so requests have stopped. Press something to try again.";
const FAILED: &str = "Blink didn't answer as expected.";
const SIGNED_OUT: &str = "Signed out.";

/// Text that must not be logged or shown.
#[derive(Clone, PartialEq)]
struct Secret(String);
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

// ---- What is kept on this PC ----

/// All that is kept: the refresh token and the hardware id made up for this PC.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Saved {
    refresh: String,
    hardware: String,
}

trait Vault: Send + Sync {
    fn load(&self) -> Option<Saved>;
    fn save(&self, saved: &Saved) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

#[cfg(not(windows))]
struct SystemVault;
#[cfg(not(windows))]
impl Vault for SystemVault {
    fn load(&self) -> Option<Saved> {
        None
    }
    fn save(&self, _: &Saved) -> Result<(), String> {
        Err("Blink cameras work on Windows only for now.".into())
    }
    fn clear(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
use vault::SystemVault;

/// Windows Credential Manager, under this account only.
#[cfg(windows)]
mod vault {
    use super::{Saved, Vault};
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};

    pub struct SystemVault;

    fn target() -> Vec<u16> {
        "RigDoctor.Blink\0".encode_utf16().collect()
    }

    impl Vault for SystemVault {
        fn load(&self) -> Option<Saved> {
            let name = target();
            let mut found: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: the system fills `found` on success; it is read within its stated length and freed.
            unsafe {
                if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 || found.is_null() {
                    return None;
                }
                let c = &*found;
                let saved = (!c.CredentialBlob.is_null())
                    .then(|| std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize))
                    .and_then(|b| serde_json::from_slice(b).ok());
                CredFree(found as *const _);
                saved
            }
        }

        fn save(&self, saved: &Saved) -> Result<(), String> {
            let mut name = target();
            let mut blob = serde_json::to_vec(saved).map_err(|_| "The sign-in couldn't be saved.".to_string())?;
            // SAFETY: a zeroed CREDENTIALW is valid; every pointer set outlives the call.
            let ok = unsafe {
                let mut c: CREDENTIALW = std::mem::zeroed();
                c.Type = CRED_TYPE_GENERIC;
                c.TargetName = name.as_mut_ptr();
                c.CredentialBlobSize = blob.len() as u32;
                c.CredentialBlob = blob.as_mut_ptr();
                c.Persist = CRED_PERSIST_LOCAL_MACHINE;
                CredWriteW(&c, 0)
            };
            if ok == 0 {
                return Err("Windows didn't keep the sign-in.".into());
            }
            Ok(())
        }

        fn clear(&self) -> Result<(), String> {
            let name = target();
            // SAFETY: a nul-terminated name and no flags.
            if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) == 0 && GetLastError() != ERROR_NOT_FOUND } {
                return Err("Windows didn't forget the saved sign-in.".into());
            }
            Ok(())
        }
    }
}

// ---- Where requests may go ----

/// Blink's hosts. Tests swap in a fake cloud; a release build has no way to.
#[derive(Clone)]
enum Hosts {
    Blink,
    #[cfg(test)]
    Fake { http: String, relay: std::net::SocketAddr, root: Vec<u8> },
}

impl Hosts {
    fn token(&self) -> String {
        match self {
            Hosts::Blink => format!("https://{SIGN_IN_HOST}/oauth/token"),
            #[cfg(test)]
            Hosts::Fake { http, .. } => format!("{http}/oauth/token"),
        }
    }

    /// The account's region is named by a reply, so it may only be a plain label under Blink's domain.
    fn rest(&self, tier: &str) -> Result<String, String> {
        if tier.is_empty() || tier.len() > 12 || !tier.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
            return Err(FAILED.into());
        }
        Ok(match self {
            Hosts::Blink => format!("https://rest-{tier}.{DOMAIN}"),
            #[cfg(test)]
            Hosts::Fake { http, .. } => http.clone(),
        })
    }
}

/// A path on the account's own host, from what a reply names: a path, or a full https address
/// of that same host. Anything else is refused.
fn own_path(base: &str, named: &str) -> Option<String> {
    let path = match named.strip_prefix("https://") {
        Some(rest) => {
            let host = base.strip_prefix("https://")?;
            rest.strip_prefix(host).filter(|p| p.starts_with('/'))?
        }
        None => named,
    };
    let plain = path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-_.?=&%".contains(&b));
    (path.starts_with('/') && !path.starts_with("//") && !path.contains("..") && plain && path.len() < 400).then(|| path.to_string())
}

/// Where a live view's video comes from.
#[derive(Debug, PartialEq)]
struct Relay {
    host: String,
    client: u32,
    conn: String,
}

/// An `immis://` address, only on Blink's own domains and the TLS port.
fn relay_of(server: &str) -> Option<Relay> {
    let url = Url::parse(server).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let ours = [DOMAIN, "blink.com"].iter().any(|d| host.strip_suffix(d).is_some_and(|h| h.ends_with('.')));
    if url.scheme() != "immis" || !ours || url.port().is_some_and(|p| p != 443) || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let client = url.query_pairs().find(|(k, _)| k == "client_id")?.1.parse().ok()?;
    let conn = url.path().rsplit('/').next()?.split("__").next()?.to_string();
    (!conn.is_empty()).then_some(Relay { host, client, conn })
}

// ---- Sign-in ----

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    ring::rand::SystemRandom::new().fill(&mut b).map_err(|_| "This PC gave no random numbers.".to_string())?;
    Ok(b)
}

/// A random version 4 UUID: Blink turns away other shapes of hardware id (blinkpy auth.py).
fn new_hardware() -> Result<String, String> {
    let mut b = random::<16>()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|b| format!("{b:02X}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()))
}

/// One sign-in under way.
#[derive(Clone)]
struct SignIn {
    verifier: Secret,
    state: Secret,
    hardware: String,
}

impl SignIn {
    fn new(hardware: String) -> Result<Self, String> {
        let text = || random::<32>().map(|b| Secret(URL_SAFE_NO_PAD.encode(b)));
        Ok(Self { verifier: text()?, state: text()?, hardware })
    }

    /// The page the window opens (blinkpy api.py, oauth_authorize_request, plus `state`).
    fn url(&self) -> Url {
        let challenge = challenge_of(&self.verifier.0);
        let params = [
            ("app_brand", "blink"),
            ("app_version", "50.1"),
            ("client_id", "ios"),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("device_brand", "Apple"),
            ("device_model", "iPhone16,1"),
            ("device_os_version", "26.1"),
            ("hardware_id", self.hardware.as_str()),
            ("redirect_uri", REDIRECT),
            ("response_type", "code"),
            ("scope", "client"),
            ("state", self.state.0.as_str()),
        ];
        Url::parse_with_params(&format!("https://{SIGN_IN_HOST}/oauth/v2/authorize"), params).expect("a fixed address")
    }
}

#[derive(Debug, PartialEq)]
enum Step {
    /// A page of Blink's sign-in: let the window show it.
    Show,
    /// The redirect back to the app, with the code.
    Code(Secret),
    Refuse,
}

/// What to do with a place the sign-in window wants to go.
fn step(url: &Url, state: &Secret) -> Step {
    if url.scheme() == "https" && url.host_str() == Some(SIGN_IN_HOST) && url.port().is_none() && url.username().is_empty() && url.password().is_none() {
        return Step::Show;
    }
    if url.as_str().strip_prefix(REDIRECT).is_none_or(|rest| !rest.starts_with('?')) || url.fragment().is_some() {
        return Step::Refuse;
    }
    let one = |name: &str| {
        let mut all = url.query_pairs().filter(|(k, _)| k == name).map(|(_, v)| v.into_owned());
        all.next().filter(|_| all.next().is_none())
    };
    match (one("code"), one("state")) {
        (Some(code), Some(s)) if !code.is_empty() && s == state.0 => Step::Code(Secret(code)),
        _ => Step::Refuse,
    }
}

// ---- What is known ----

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct System {
    pub id: u32,
    pub name: String,
    pub armed: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Camera {
    pub id: u32,
    pub system: u32,
    pub name: String,
    pub mini: bool,
    pub online: bool,
    pub battery_low: Option<bool>,
    pub motion_on: Option<bool>,
    /// Unix seconds.
    pub picture_at: Option<u64>,
    pub motion_at: Option<u64>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Cameras {
    pub state: &'static str,
    pub trouble: Option<String>,
    pub systems: Vec<System>,
    pub cameras: Vec<Camera>,
    pub watching: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Model {
    Camera,
    Mini,
    Doorbell,
}

/// What Blink calls a camera. Never leaves this file.
#[derive(Clone)]
struct Device {
    network: u64,
    id: u64,
    model: Model,
    serial: String,
    /// The path of its latest picture.
    picture: Option<String>,
}

struct Listed {
    systems: Vec<(u64, System)>,
    cameras: Vec<(Device, Camera)>,
}

/// An id, which Blink writes as a number or as text.
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn name_of(v: &Value) -> String {
    let name: String = v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(60).collect();
    if name.is_empty() { "Unnamed".into() } else { name }
}

/// Days from 1970-01-01, and back (Howard Hinnant's civil calendar sums).
fn days_from(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn date_of(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// "2027-01-01T10:20:30+00:00" as Unix seconds.
fn unix_of(text: &str) -> Option<u64> {
    let t = text.get(..19)?;
    let n = |a: usize, b: usize| t.get(a..b)?.parse::<i64>().ok().filter(|n| (0..10_000).contains(n));
    let (y, mo, d, h, mi, s) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    let zone = text.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let off = match zone.chars().next() {
        None | Some('Z') => 0,
        Some(sign @ ('+' | '-')) => {
            let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
            let v: i64 = digits.get(..4)?.parse().ok()?;
            (v / 100 * 3600 + v % 100 * 60) * if sign == '-' { -1 } else { 1 }
        }
        _ => return None,
    };
    u64::try_from(days_from(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s - off).ok()
}

/// The way Blink writes a time in a query (blinkpy helpers/util.py, get_time).
fn blink_time(unix: u64) -> String {
    let (y, m, d) = date_of((unix / 86_400) as i64);
    let s = unix % 86_400;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}+0000", s / 3600, s / 60 % 60, s % 60)
}

/// The newest picture's path. Blink gives a path, or only a time from which one is built
/// (blinkpy camera.py, update_images).
fn picture_path(base: &str, account: u64, network: u64, id: u64, kind: &str, thumbnail: &Value) -> Option<String> {
    if let Some(at) = number(thumbnail) {
        let plain = !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        return plain.then(|| format!("/api/v3/media/accounts/{account}/networks/{network}/{kind}/{id}/thumbnail/thumbnail.jpg?ts={at}&ext="));
    }
    let named = thumbnail.as_str().filter(|t| !t.is_empty())?;
    let full = if named.contains("?ts=") || named.ends_with("&ext=") { named.to_string() } else { format!("{named}.jpg") };
    own_path(base, &full)
}

fn picture_time(path: &str) -> Option<u64> {
    let at: u64 = path.split_once("?ts=")?.1.split('&').next()?.parse().ok()?;
    Some(if at > 100_000_000_000 { at / 1000 } else { at })
}

/// The home screen as lists. `ids` keeps the small number each thing was given. None when the reply
/// has no list of systems, so that an odd reply doesn't empty the last good list.
fn listed(home: &Value, motion: &Value, base: &str, account: u64, ids: &mut HashMap<(u8, u64, u64), u32>) -> Option<Listed> {
    let mut number_for = |key| {
        let next = ids.len() as u32 + 1;
        *ids.entry(key).or_insert(next)
    };
    let mut systems = Vec::new();
    for n in home.get("networks")?.as_array()?.iter().take(CAMERAS_MAX) {
        let Some(id) = n.get("id").and_then(number) else { continue };
        let armed = n.get("armed").and_then(Value::as_bool).unwrap_or(false);
        systems.push((id, System { id: number_for((0, id, 0)), name: name_of(&n["name"]), armed }));
    }
    let clips = motion.get("media").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut cameras = Vec::new();
    for (list, model) in [("cameras", Model::Camera), ("owls", Model::Mini), ("doorbells", Model::Doorbell)] {
        for c in home.get(list).and_then(Value::as_array).into_iter().flatten() {
            let (Some(id), Some(network)) = (c.get("id").and_then(number), c.get("network_id").and_then(number)) else { continue };
            let Some(system) = systems.iter().find(|s| s.0 == network).map(|s| s.1.id) else { continue };
            if cameras.len() == CAMERAS_MAX {
                break;
            }
            let picture = picture_path(base, account, network, id, c["type"].as_str().unwrap_or(""), &c["thumbnail"]);
            let motion_at = clips
                .iter()
                .filter(|m| m["device_name"] == c["name"] && m.get("network_id").and_then(number).is_none_or(|n| n == network))
                .filter_map(|m| unix_of(m["created_at"].as_str()?))
                .max();
            let battery = c["battery"].as_str().or_else(|| c["battery_state"].as_str());
            let camera = Camera {
                id: number_for((1 + model as u8, network, id)),
                system,
                name: name_of(&c["name"]),
                mini: model == Model::Mini,
                // blinkpy helpers/constants.py, ONLINE.
                online: matches!(c["status"].as_str(), Some("online" | "done")),
                battery_low: battery.filter(|_| model != Model::Mini).map(|b| b != "ok"),
                motion_on: c["enabled"].as_bool(),
                picture_at: picture.as_deref().and_then(picture_time),
                motion_at,
            };
            let serial = c["serial"].as_str().unwrap_or("").to_string();
            cameras.push((Device { network, id, model, serial, picture }, camera));
        }
    }
    Some(Listed { systems, cameras })
}

// ---- Requests ----

#[derive(Clone)]
struct Access {
    token: Secret,
    good_until: Instant,
    account: u64,
    base: String,
}

struct Live {
    camera: u32,
    stop: watch::Sender<bool>,
    ended: watch::Receiver<bool>,
}

#[derive(Default)]
struct State {
    /// Raised by sign-out: anything begun before it is dropped.
    generation: u64,
    loaded: bool,
    saved: Option<Saved>,
    access: Option<Access>,
    /// Blink no longer takes the saved sign-in.
    need_sign_in: bool,
    /// Why requests have stopped until the user presses something.
    stopped: Option<&'static str>,
    failures: usize,
    not_before: Option<Instant>,
    trouble: Option<String>,
    asked: Option<Instant>,
    ids: HashMap<(u8, u64, u64), u32>,
    systems: Vec<(u64, System)>,
    cameras: Vec<(Device, Camera)>,
    pictures: HashMap<u32, (String, Vec<u8>)>,
    snapped: HashMap<u32, Instant>,
    armed_at: HashMap<u32, Instant>,
    sign_in: Option<SignIn>,
    live: Option<Live>,
}

struct Blink {
    hosts: Hosts,
    http: reqwest::Client,
    vault: Box<dyn Vault>,
    clock: Box<dyn Fn() -> Instant + Send + Sync>,
    /// A second, for everything that waits.
    second: Duration,
    changed: Box<dyn Fn() + Send + Sync>,
    state: Mutex<State>,
    renewing: tokio::sync::Mutex<()>,
    listing: tokio::sync::Mutex<()>,
}

/// A reply's body, read only as far as `max`.
async fn body(mut reply: reqwest::Response, max: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = reply.chunk().await.ok()? {
        if out.len() + chunk.len() > max {
            return None;
        }
        out.extend_from_slice(&chunk);
    }
    Some(out)
}

impl Blink {
    fn new(hosts: Hosts, vault: Box<dyn Vault>, changed: Box<dyn Fn() + Send + Sync>) -> Self {
        // No redirects: a reply must not be able to send the token somewhere else.
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(20));
        #[cfg(not(test))]
        let http = http.https_only(true);
        Self {
            hosts,
            http: http.build().expect("a plain client"),
            vault,
            clock: Box::new(Instant::now),
            second: Duration::from_secs(1),
            changed,
            state: Mutex::new(State::default()),
            renewing: Default::default(),
            listing: Default::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.loaded {
            s.loaded = true;
            s.saved = self.vault.load();
        }
        s
    }

    fn now(&self) -> Instant {
        (self.clock)()
    }

    /// The user pressed something: a stop is lifted. A wait after a failure is not.
    fn press(&self) {
        let mut s = self.lock();
        if s.stopped.take().is_some() {
            s.trouble = None;
        }
    }

    /// Whether a request may be made now, and if not, why.
    fn may_ask(&self) -> Result<(), String> {
        let s = self.lock();
        if s.need_sign_in {
            return Err(SIGN_IN_AGAIN.into());
        }
        if s.saved.is_none() && s.access.is_none() {
            return Err(SIGN_IN_FIRST.into());
        }
        if let Some(why) = s.stopped {
            return Err(why.into());
        }
        match s.not_before.map(|t| t.saturating_duration_since(self.now())) {
            Some(left) if !left.is_zero() => Err(format!("{FAILED} Trying again in {} min.", left.as_secs().div_ceil(60))),
            _ => Ok(()),
        }
    }

    /// Records a failure that began in `generation`, and gives the words for it.
    fn fail(&self, generation: u64, stop: Option<&'static str>) -> String {
        let text = stop.unwrap_or(FAILED).to_string();
        {
            let mut s = self.lock();
            if s.generation != generation {
                return SIGNED_OUT.into();
            }
            match stop {
                Some(SIGN_IN_AGAIN) => (s.need_sign_in, s.access) = (true, None),
                Some(why) => s.stopped = Some(why),
                None => {
                    let wait = WAITS[s.failures.min(WAITS.len() - 1)];
                    s.failures += 1;
                    s.not_before = Some(self.now() + Duration::from_secs(wait * 60));
                }
            }
            s.trouble = Some(text.clone());
        }
        (self.changed)();
        text
    }

    /// A good access token: the one held, or one from a refresh. `stale` is a token just turned away.
    /// It runs on its own task, so that a dropped caller can't lose a new refresh token.
    async fn access(self: &Arc<Self>, stale: Option<Secret>) -> Result<Access, String> {
        let this = self.clone();
        tauri::async_runtime::spawn(async move { this.renew(stale).await }).await.map_err(|_| FAILED.to_string())?
    }

    async fn renew(&self, stale: Option<Secret>) -> Result<Access, String> {
        let _one = self.renewing.lock().await;
        self.may_ask()?;
        let (generation, saved) = {
            let s = self.lock();
            if let Some(a) = s.access.as_ref().filter(|a| a.good_until > self.now() && Some(&a.token) != stale.as_ref()) {
                return Ok(a.clone());
            }
            (s.generation, s.saved.clone().ok_or(SIGN_IN_FIRST)?)
        };
        // blinkpy api.py, oauth_refresh_token.
        let form = [("grant_type", "refresh_token"), ("refresh_token", &saved.refresh), ("client_id", "ios"), ("scope", "client"), ("hardware_id", &saved.hardware)];
        self.tokens(generation, &form, &saved.hardware, false).await
    }

    /// Asks the token address, keeps the refresh token, and then, if not yet known, asks which
    /// region the account is in.
    async fn tokens(&self, generation: u64, form: &[(&str, &str)], hardware: &str, signing_in: bool) -> Result<Access, String> {
        let sent = self.http.post(self.hosts.token()).header("User-Agent", APP_AGENT).header("Accept", "*/*").form(form).send().await;
        let reply = match sent {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                let stop = match r.status().as_u16() {
                    403 | 406 | 429 => BLOCKED,
                    400 | 401 if !signing_in => SIGN_IN_AGAIN,
                    _ => NO_REFRESH,
                };
                return Err(self.fail(generation, Some(stop)));
            }
            Err(_) => return Err(self.fail(generation, Some(NO_REFRESH))),
        };
        let json: Option<Value> = body(reply, JSON_MAX).await.and_then(|b| serde_json::from_slice(&b).ok());
        let text = |key: &str| json.as_ref()?.get(key)?.as_str().filter(|t| !t.is_empty()).map(str::to_string);
        let Some(token) = text("access_token") else { return Err(self.fail(generation, Some(NO_REFRESH))) };
        // Left out means the one held stays good (blinkpy auth.py, _process_token_data).
        let held = self.lock().saved.as_ref().map(|s| s.refresh.clone()).filter(|_| !signing_in);
        let Some(refresh) = text("refresh_token").or(held) else { return Err(self.fail(generation, Some(NO_REFRESH))) };
        let seconds = json.as_ref().and_then(|j| j["expires_in"].as_u64()).unwrap_or(3600).min(86_400);
        let saved = Saved { refresh, hardware: hardware.to_string() };
        // Saved before anything else can fail: the old one may no longer work.
        let known = {
            let mut s = self.lock();
            if s.generation != generation {
                return Err(SIGNED_OUT.into());
            }
            self.vault.save(&saved)?;
            s.saved = Some(saved);
            s.access.as_ref().filter(|_| !signing_in).map(|a| (a.account, a.base.clone()))
        };
        let (account, base) = match known {
            Some(k) => k,
            None => self.tier(generation, &token).await?,
        };
        let good_until = self.now() + Duration::from_secs(seconds.saturating_sub(60));
        let access = Access { token: Secret(token), good_until, account, base };
        let mut s = self.lock();
        if s.generation != generation {
            return Err(SIGNED_OUT.into());
        }
        s.access = Some(access.clone());
        Ok(access)
    }

    /// Which region's host holds the account (blinkpy api.py, request_tier).
    async fn tier(&self, generation: u64, token: &str) -> Result<(u64, String), String> {
        let base = self.hosts.rest("prod")?;
        let url = format!("{base}/api/v1/users/tier_info");
        let sent = self.http.get(url).header("User-Agent", TIER_AGENT).header("Content-Type", "application/x-www-form-urlencoded").bearer_auth(token).send().await;
        let reply = match sent {
            Ok(r) if r.status().is_success() => r,
            Ok(r) if matches!(r.status().as_u16(), 403 | 406 | 429) => return Err(self.fail(generation, Some(BLOCKED))),
            _ => return Err(self.fail(generation, None)),
        };
        let json: Option<Value> = body(reply, JSON_MAX).await.and_then(|b| serde_json::from_slice(&b).ok());
        let found = json.as_ref().and_then(|j| Some((number(j.get("account_id")?)?, self.hosts.rest(j.get("tier")?.as_str()?).ok()?)));
        found.ok_or_else(|| self.fail(generation, None))
    }

    fn send(&self, access: &Access, method: Method, path: &str, json: Option<&Value>) -> reqwest::RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", access.base)).header("User-Agent", APP_AGENT).header("Content-Type", "application/json").bearer_auth(&access.token.0);
        match json {
            Some(j) => request.body(j.to_string()),
            None => request,
        }
    }

    /// One request to the account's host, under the rules for failures. `path` is made from the
    /// access held, which knows the account's number.
    async fn ask(self: &Arc<Self>, method: Method, path: impl Fn(&Access) -> String, json: Option<&Value>, max: usize) -> Result<Vec<u8>, String> {
        let generation = self.lock().generation;
        let mut access = self.access(None).await?;
        let mut renewed = false;
        loop {
            self.may_ask()?;
            if self.lock().generation != generation {
                return Err(SIGNED_OUT.into());
            }
            let sent = self.send(&access, method.clone(), &path(&access), json).send().await;
            let status = sent.as_ref().map(|r| r.status().as_u16()).ok();
            match (status, sent) {
                (Some(200..=299), Ok(reply)) => {
                    let Some(bytes) = body(reply, max).await else { return Err(self.fail(generation, None)) };
                    let mut s = self.lock();
                    if s.generation != generation {
                        return Err(SIGNED_OUT.into());
                    }
                    (s.failures, s.not_before) = (0, None);
                    return Ok(bytes);
                }
                (Some(401), _) if !renewed => {
                    renewed = true;
                    access = self.access(Some(access.token.clone())).await?;
                }
                (Some(401), _) => return Err(self.fail(generation, Some(SIGN_IN_AGAIN))),
                (Some(403 | 406 | 429), _) => return Err(self.fail(generation, Some(BLOCKED))),
                _ => return Err(self.fail(generation, None)),
            }
        }
    }

    async fn ask_json(self: &Arc<Self>, method: Method, path: impl Fn(&Access) -> String, json: Option<&Value>) -> Result<Value, String> {
        let generation = self.lock().generation;
        let bytes = self.ask(method, path, json, JSON_MAX).await?;
        serde_json::from_slice(&bytes).map_err(|_| self.fail(generation, None))
    }

    // ---- The list ----

    /// Asks Blink for the home screen and recent motion, and keeps them.
    async fn refresh(self: &Arc<Self>) -> Result<(), String> {
        let generation = {
            let mut s = self.lock();
            s.asked = Some(self.now());
            s.generation
        };
        // blinkpy api.py, request_homescreen.
        let home = self.ask_json(Method::GET, |a| format!("/api/v3/accounts/{}/homescreen", a.account), None).await?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let since = blink_time(now.saturating_sub(MOTION_DAYS * 86_400)).replace(':', "%3A").replace('+', "%2B");
        // blinkpy api.py, _request_media_page: a post, first page only.
        let motion = self.ask_json(Method::POST, |a| format!("/api/v4/accounts/{}/media?start_time={since}", a.account), None).await;
        let differs = {
            let mut guard = self.lock();
            let s = &mut *guard;
            let Some(access) = s.access.clone().filter(|_| s.generation == generation) else { return Err(SIGNED_OUT.into()) };
            let empty = Value::Null;
            let list = listed(&home, motion.as_ref().unwrap_or(&empty), &access.base, access.account, &mut s.ids);
            list.map(|mut list| {
                // Without the clips, what was known of the last motion stays.
                if motion.is_err() {
                    for (_, c) in &mut list.cameras {
                        c.motion_at = s.cameras.iter().find(|o| o.1.id == c.id).and_then(|o| o.1.motion_at);
                    }
                }
                let mut differs = s.systems != list.systems || !s.cameras.iter().map(|c| &c.1).eq(list.cameras.iter().map(|c| &c.1));
                (s.systems, s.cameras) = (list.systems, list.cameras);
                if motion.is_ok() {
                    differs |= s.trouble.take().is_some();
                }
                differs
            })
        };
        match differs {
            None => Err(self.fail(generation, None)),
            Some(differs) => {
                if differs {
                    (self.changed)();
                }
                motion.map(drop)
            }
        }
    }

    /// From memory, after asking Blink if it has not been asked for a minute.
    async fn cameras(self: &Arc<Self>) -> Cameras {
        {
            let _one = self.listing.lock().await;
            let due = self.lock().asked.is_none_or(|at| self.now().saturating_duration_since(at) >= LIST_EVERY);
            if due && self.may_ask().is_ok() {
                // A failure is recorded, and shown from memory below.
                let _ = self.refresh().await;
            }
        }
        let s = self.lock();
        let state = match (s.saved.is_none() || s.need_sign_in, s.trouble.is_some()) {
            (true, _) => "out",
            (false, true) => "trouble",
            (false, false) => "ready",
        };
        Cameras {
            state,
            trouble: s.trouble.clone(),
            systems: s.systems.iter().map(|x| x.1.clone()).collect(),
            cameras: s.cameras.iter().map(|x| x.1.clone()).collect(),
            watching: s.live.as_ref().map(|l| l.camera),
        }
    }

    fn device(&self, id: u32) -> Result<Device, String> {
        self.lock().cameras.iter().find(|c| c.1.id == id).map(|c| c.0.clone()).ok_or_else(|| "That camera isn't on the list.".into())
    }

    async fn picture(self: &Arc<Self>, id: u32) -> Result<Vec<u8>, String> {
        let path = self.device(id)?.picture.ok_or("This camera has no picture yet.")?;
        if let Some((_, jpeg)) = self.lock().pictures.get(&id).filter(|p| p.0 == path) {
            return Ok(jpeg.clone());
        }
        let generation = self.lock().generation;
        let jpeg = self.ask(Method::GET, |_| path.clone(), None, JPEG_MAX).await?;
        if !jpeg.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Err(self.fail(generation, None));
        }
        let mut s = self.lock();
        if s.generation != generation {
            return Err(SIGNED_OUT.into());
        }
        s.pictures.insert(id, (path, jpeg.clone()));
        Ok(jpeg)
    }

    // ---- Commands that Blink carries out ----

    /// Waits for Blink's command to finish (blinkpy api.py, wait_for_command).
    async fn finish(self: &Arc<Self>, network: u64, reply: &Value) -> Result<(), String> {
        let command = reply.get("id").and_then(number).ok_or("Blink didn't take the request. The system may be busy.")?;
        for _ in 0..60 {
            let status = self.ask_json(Method::GET, |_| format!("/network/{network}/command/{command}"), None).await?;
            if status["status_code"].as_u64() != Some(908) {
                return Err("Blink said the request failed.".into());
            }
            if status["complete"].as_bool() == Some(true) {
                return Ok(());
            }
            tokio::time::sleep(self.second).await;
        }
        Err("Blink didn't finish the request in time.".into())
    }

    async fn snap(self: &Arc<Self>, id: u32) -> Result<(), String> {
        self.press();
        let d = self.device(id)?;
        self.may_ask()?;
        {
            let now = self.now();
            let mut s = self.lock();
            if s.snapped.get(&id).is_some_and(|at| now.saturating_duration_since(*at) < SNAP_EVERY) {
                return Err("A new picture was just taken. Try again in a minute.".into());
            }
            s.snapped.insert(id, now);
        }
        // blinkpy api.py, _CAMERA_ACTION_PATTERNS "snap".
        let path = |a: &Access| match d.model {
            Model::Camera => format!("/network/{}/camera/{}/thumbnail", d.network, d.id),
            Model::Mini => format!("/api/v1/accounts/{}/networks/{}/owls/{}/thumbnail", a.account, d.network, d.id),
            Model::Doorbell => format!("/api/v1/accounts/{}/networks/{}/doorbells/{}/thumbnail", a.account, d.network, d.id),
        };
        let reply = self.ask_json(Method::POST, path, None).await?;
        self.finish(d.network, &reply).await?;
        // The list holds the new picture's address.
        let _one = self.listing.lock().await;
        self.refresh().await
    }

    async fn arm(self: &Arc<Self>, system: u32, on: bool) -> Result<(), String> {
        self.press();
        let network = self.lock().systems.iter().find(|s| s.1.id == system).map(|s| s.0).ok_or("That system isn't on the list.")?;
        self.may_ask()?;
        {
            let now = self.now();
            let mut s = self.lock();
            if s.armed_at.get(&system).is_some_and(|at| now.saturating_duration_since(*at) < ARM_EVERY) {
                return Err("Wait a few seconds before changing this again.".into());
            }
            s.armed_at.insert(system, now);
        }
        let word = if on { "arm" } else { "disarm" };
        // blinkpy api.py, request_system_arm and request_system_disarm.
        let reply = self.ask_json(Method::POST, |a| format!("/api/v1/accounts/{}/networks/{network}/state/{word}", a.account), None).await?;
        self.finish(network, &reply).await?;
        if let Some(s) = self.lock().systems.iter_mut().find(|s| s.0 == network) {
            s.1.armed = on;
        }
        (self.changed)();
        Ok(())
    }

    // ---- Sign-in and out ----

    /// None when there is no window to open: a stop was lifted and the saved sign-in is tried again.
    fn begin_sign_in(&self) -> Result<Option<SignIn>, String> {
        let mut s = self.lock();
        if s.saved.is_some() && !s.need_sign_in && s.trouble.is_some() {
            if s.stopped.take().is_some() {
                s.trouble = None;
            }
            s.asked = None;
            drop(s);
            (self.changed)();
            return Ok(None);
        }
        let hardware = match &s.saved {
            Some(saved) => saved.hardware.clone(),
            None => new_hardware()?,
        };
        let sign_in = SignIn::new(hardware)?;
        s.sign_in = Some(sign_in.clone());
        Ok(Some(sign_in))
    }

    /// Trades the code for tokens. Only once, and only for the sign-in now under way.
    async fn complete_sign_in(&self, state: &Secret, code: Secret) -> Result<(), String> {
        let _one = self.renewing.lock().await;
        let (generation, sign_in) = {
            let mut s = self.lock();
            let sign_in = s.sign_in.take_if(|p| p.state == *state).ok_or("That sign-in is over.")?;
            (s.need_sign_in, s.stopped, s.trouble, s.access, s.failures, s.not_before) = (false, None, None, None, 0, None);
            (s.generation, sign_in)
        };
        // blinkpy api.py, oauth_exchange_code_for_token.
        let form = [
            ("app_brand", "blink"),
            ("client_id", "ios"),
            ("code", &code.0),
            ("code_verifier", &sign_in.verifier.0),
            ("grant_type", "authorization_code"),
            ("hardware_id", &sign_in.hardware),
            ("redirect_uri", REDIRECT),
            ("scope", "client"),
        ];
        let done = self.tokens(generation, &form, &sign_in.hardware, true).await;
        {
            let mut s = self.lock();
            if s.generation == generation {
                s.asked = None;
                if let Err(e) = &done {
                    s.trouble = Some(e.clone());
                }
            }
        }
        (self.changed)();
        done.map(drop)
    }

    /// Forgets the saved sign-in and everything in memory.
    async fn sign_out(&self) -> Result<(), String> {
        self.stop_live().await;
        let cleared = {
            let mut s = self.lock();
            let live = s.live.take();
            let generation = s.generation + 1;
            *s = State { generation, loaded: true, live, ..Default::default() };
            self.vault.clear()
        };
        (self.changed)();
        cleared
    }

    // ---- Live view ----

    /// Ends the live view, if there is one, and waits until Blink has been told.
    async fn stop_live(&self) {
        let ended = self.lock().live.as_ref().map(|l| {
            let _ = l.stop.send(true);
            l.ended.clone()
        });
        if let Some(mut ended) = ended {
            let _ = tokio::time::timeout(Duration::from_secs(8), ended.wait_for(|e| *e)).await;
        }
    }

    /// Starts a live view and returns once video can flow.
    async fn watch(self: &Arc<Self>, id: u32, viewer: Viewer) -> Result<(), String> {
        self.press();
        let device = self.device(id)?;
        self.may_ask()?;
        // Asking about a game talks to the League client, so it is done off the async threads.
        let game = viewer.game.clone();
        if tauri::async_runtime::spawn_blocking(move || game()).await.unwrap_or(true) {
            return Err("Live view waits until the game is over.".into());
        }
        let (stop, stopped) = watch::channel(false);
        let (end, ended) = watch::channel(false);
        {
            let mut s = self.lock();
            if s.live.is_some() {
                return Err("A live view is already open.".into());
            }
            s.live = Some(Live { camera: id, stop, ended });
        }
        let (ready, waiting) = oneshot::channel();
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            this.live_session(device, viewer, ready, stopped).await;
            this.lock().live = None;
            let _ = end.send(true);
            (this.changed)();
        });
        let started = waiting.await.unwrap_or_else(|_| Err("The live view couldn't start.".into()));
        if started.is_ok() {
            (self.changed)();
        }
        started
    }

    /// One live view from Blink's yes to Blink being told it is over.
    async fn live_session(self: &Arc<Self>, d: Device, viewer: Viewer, ready: oneshot::Sender<Result<(), String>>, stopped: watch::Receiver<bool>) {
        if d.serial.is_empty() {
            let _ = ready.send(Err("Blink didn't give what live view needs for this camera.".into()));
            return;
        }
        // blinkpy api.py, _CAMERA_ACTION_PATTERNS "liveview".
        let path = |a: &Access| {
            let (v, kind) = match d.model {
                Model::Camera => (6, "cameras"),
                Model::Mini => (2, "owls"),
                Model::Doorbell => (2, "doorbells"),
            };
            format!("/api/v{v}/accounts/{}/networks/{}/{kind}/{}/liveview", a.account, d.network, d.id)
        };
        let ask = serde_json::json!({"intent": "liveview", "motion_event_start_time": null});
        let reply = match self.ask_json(Method::POST, path, Some(&ask)).await {
            Ok(r) => r,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        let command = reply.get("command_id").or_else(|| reply.get("commandId")).and_then(number);
        // Held now: Blink is told it is over even if the sign-in is forgotten or requests stop.
        let access = self.lock().access.clone();
        // On its own task, so that even a panic in it leaves the lines below to run.
        let this = self.clone();
        let network = d.network;
        let _ = tauri::async_runtime::spawn(async move { this.stream(d, reply, command, viewer, ready, stopped).await }).await;
        if let (Some(command), Some(access)) = (command, access) {
            let access = self.lock().access.clone().unwrap_or(access);
            // blinkpy api.py, request_command_done.
            let _ = self.send(&access, Method::POST, &format!("/network/{network}/command/{command}/done/"), None).send().await;
        }
    }

    /// Connects to the relay and passes video on until something ends it. The socket closes on return.
    async fn stream(self: Arc<Self>, d: Device, reply: Value, command: Option<u64>, viewer: Viewer, ready: oneshot::Sender<Result<(), String>>, mut stopped: watch::Receiver<bool>) {
        let token = reply.get("liveview_token").or_else(|| reply.get("liveViewToken")).or_else(|| reply.get("token")).and_then(Value::as_str);
        let (Some(relay), Some(token)) = (reply["server"].as_str().and_then(relay_of), token) else {
            let _ = ready.send(Err("Blink offered a live view this app won't connect to.".into()));
            return;
        };
        if *stopped.borrow() {
            let _ = ready.send(Err("The live view was stopped.".into()));
            return;
        }
        let header = auth_header(&d.serial, &relay, token);
        let connect = async {
            let mut socket = self.connect(&relay.host).await?;
            socket.write_all(&header).await.ok()?;
            socket.flush().await.ok()?;
            Some(socket)
        };
        let socket = tokio::select! {
            s = tokio::time::timeout(Duration::from_secs(15), connect) => s.ok().flatten(),
            _ = stopped.wait_for(|s| *s) => None,
        };
        let Some(socket) = socket else {
            let _ = ready.send(Err("The live video server couldn't be reached securely.".into()));
            return;
        };
        let _ = ready.send(Ok(()));
        let every = reply["polling_interval"].as_u64().unwrap_or(15).clamp(1, 60) as u32;
        let (read, write) = tokio::io::split(socket);
        let (game, gone) = (viewer.game.clone(), viewer.gone);
        tokio::select! {
            _ = relay_video(read, viewer.show, self.second) => {}
            _ = keep_alive(write, self.second) => {}
            _ = self.follow(d.network, command, every) => {}
            _ = stopped.wait_for(|s| *s) => {}
            _ = tokio::time::sleep(self.second * LIVE_LONGEST) => {}
            _ = async {
                let mut seconds = 0u32;
                loop {
                    tokio::time::sleep(self.second).await;
                    seconds += 1;
                    if gone() {
                        break;
                    }
                    if seconds.is_multiple_of(GAME_EVERY) {
                        let game = game.clone();
                        if tauri::async_runtime::spawn_blocking(move || game()).await.unwrap_or(true) {
                            break;
                        }
                    }
                }
            } => {}
        }
    }

    /// Asks after the live view's command, as the app does (blinkpy livestream.py, poll). It returns
    /// only when requests have been stopped, which ends the live view.
    async fn follow(self: &Arc<Self>, network: u64, command: Option<u64>, every: u32) {
        let Some(command) = command else { return std::future::pending().await };
        loop {
            match self.ask_json(Method::GET, |_| format!("/network/{network}/command/{command}"), None).await {
                Ok(status) => {
                    let over = status["status_code"].as_u64() != Some(908)
                        || status["commands"].as_array().into_iter().flatten().any(|c| number(&c["id"]) == Some(command) && !matches!(c["state_condition"].as_str(), Some("new" | "running")));
                    if over {
                        break;
                    }
                }
                Err(_) => {
                    let s = self.lock();
                    if s.stopped.is_some() || s.need_sign_in || s.saved.is_none() {
                        return;
                    }
                    break;
                }
            }
            tokio::time::sleep(self.second * every).await;
        }
        std::future::pending().await
    }

    /// TLS to the relay, its certificate checked against the public roots. blinkpy turns that
    /// check off (livestream.py, auth); this does not.
    async fn connect(&self, host: &str) -> Option<tokio_rustls::client::TlsStream<tokio::net::TcpStream>> {
        #[allow(unused_mut)]
        let mut roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let address = (host.to_string(), 443u16);
        #[cfg(test)]
        let address = match &self.hosts {
            Hosts::Fake { relay, root, .. } => {
                if !root.is_empty() {
                    roots.add(root.clone().into()).ok()?;
                }
                (relay.ip().to_string(), relay.port())
            }
            Hosts::Blink => address,
        };
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .ok()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let tcp = tokio::net::TcpStream::connect(address).await.ok()?;
        let name = rustls::pki_types::ServerName::try_from(host.to_string()).ok()?;
        tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp).await.ok()
    }
}

/// Where a live view goes, and what ends it from outside.
struct Viewer {
    /// Takes video. False when it can't be delivered.
    show: Box<dyn Fn(Vec<u8>) -> bool + Send + Sync>,
    /// The window is gone.
    gone: Box<dyn Fn() -> bool + Send + Sync>,
    /// A game is running or about to start. May block.
    game: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// The 122 bytes the relay is told first (blinkpy livestream.py, get_auth_header).
fn auth_header(serial: &str, relay: &Relay, token: &str) -> Vec<u8> {
    fn field(out: &mut Vec<u8>, text: &str, len: usize) {
        let mut bytes = text.as_bytes()[..text.len().min(len)].to_vec();
        bytes.resize(len, 0);
        out.extend((len as u32).to_be_bytes());
        out.extend(bytes);
    }
    let mut out = vec![0, 0, 0, 0x28];
    field(&mut out, serial, 16);
    out.extend(relay.client.to_be_bytes());
    out.extend([0x01, 0x08]);
    field(&mut out, token, 64);
    field(&mut out, &relay.conn, 16);
    out.extend([0, 0, 0, 1]);
    out
}

/// The relay drops a viewer that goes quiet: a keep-alive every 10 s and latency figures (all zero)
/// every second (blinkpy livestream.py, send).
async fn keep_alive(mut out: impl AsyncWrite + Unpin, second: Duration) {
    let mut latency = vec![0x12, 0, 0, 0x03, 0xe8, 0, 0, 0, 24];
    latency.resize(9 + 24, 0);
    for beat in 0u32.. {
        if beat % 10 == 0 {
            let mut alive = vec![0x0A];
            alive.extend((beat / 10 + 1).to_be_bytes());
            alive.extend([0; 4]);
            if out.write_all(&alive).await.is_err() {
                return;
            }
        }
        if out.write_all(&latency).await.is_err() || out.flush().await.is_err() {
            return;
        }
        tokio::time::sleep(second).await;
    }
}

/// Whole MPEG-TS packets out of a payload. `carry` holds the start of a packet split over two, so
/// it stays shorter than one. Anything out of step is dropped.
fn ts_packets(carry: &mut Vec<u8>, payload: &[u8]) -> Vec<u8> {
    if carry.is_empty() && payload.first() != Some(&0x47) {
        return Vec::new();
    }
    let mut all = std::mem::take(carry);
    all.extend_from_slice(payload);
    let mut good = 0;
    while all.len() - good >= TS && all[good] == 0x47 {
        good += TS;
    }
    if all.len() - good < TS && all.get(good) == Some(&0x47) {
        carry.extend_from_slice(&all[good..]);
    }
    all.truncate(good);
    all
}

/// Reads the relay's packets until it ends, breaks the rules, goes quiet or the video can't be
/// delivered. Every length is bounded (blinkpy livestream.py, recv, has no bound).
async fn relay_video(mut from: impl AsyncRead + Unpin, show: Box<dyn Fn(Vec<u8>) -> bool + Send + Sync>, second: Duration) {
    let (mut carry, mut junk) = (Vec::new(), 0usize);
    let mut until = tokio::time::Instant::now() + second * FIRST_VIDEO;
    loop {
        let packet = async {
            let mut head = [0u8; 9];
            from.read_exact(&mut head).await.ok()?;
            let len = u32::from_be_bytes([head[5], head[6], head[7], head[8]]) as usize;
            if len > PACKET_MAX {
                return None;
            }
            let mut payload = vec![0; len];
            from.read_exact(&mut payload).await.ok()?;
            Some((head[0], payload))
        };
        let Ok(Some((kind, payload))) = tokio::time::timeout_at(until, packet).await else { return };
        let video = if kind == 0 { ts_packets(&mut carry, &payload) } else { Vec::new() };
        if video.is_empty() {
            junk += payload.len() + 9;
            if junk > JUNK_MAX || tokio::time::Instant::now() >= until {
                return;
            }
            // A flood of tiny packets must not keep other work waiting.
            tokio::task::yield_now().await;
            continue;
        }
        junk = 0;
        until = tokio::time::Instant::now() + second * SILENCE;
        if !show(video) {
            return;
        }
    }
}

// ---- Commands ----

static BLINK: OnceLock<Arc<Blink>> = OnceLock::new();

fn blink(app: &AppHandle) -> Arc<Blink> {
    let app = app.clone();
    BLINK
        .get_or_init(move || {
            let changed = move || {
                let _ = app.emit(CHANGED, ());
            };
            Arc::new(Blink::new(Hosts::Blink, Box::new(SystemVault), Box::new(changed)))
        })
        .clone()
}

/// Called as the app quits: an open live view is ended and Blink told.
pub fn shutdown() {
    if let Some(blink) = BLINK.get() {
        tauri::async_runtime::block_on(blink.stop_live());
    }
}

/// Lets a page play the live view, which it does from a `blob:` address. Done here and not in
/// tauri.conf.json, so that a build without this feature keeps its policy as it was.
pub fn allow_video(config: &mut tauri::Config) {
    use tauri::utils::config::{Csp, CspDirectiveSources};
    if let Some(Csp::DirectiveMap(csp)) = &mut config.app.security.csp {
        csp.insert("media-src".into(), CspDirectiveSources::Inline("'self' blob:".into()));
    }
}

#[tauri::command]
pub async fn home_cameras(app: AppHandle, window: WebviewWindow) -> Result<Cameras, String> {
    crate::home::may(window.label())?;
    Ok(blink(&app).cameras().await)
}

#[tauri::command]
pub async fn home_camera_picture(app: AppHandle, window: WebviewWindow, id: u32) -> Result<tauri::ipc::Response, String> {
    crate::home::may(window.label())?;
    blink(&app).picture(id).await.map(tauri::ipc::Response::new)
}

#[tauri::command]
pub async fn home_camera_snap(app: AppHandle, window: WebviewWindow, id: u32) -> Result<(), String> {
    crate::home::may(window.label())?;
    blink(&app).snap(id).await
}

#[tauri::command]
pub async fn home_cameras_arm(app: AppHandle, window: WebviewWindow, system: u32, on: bool) -> Result<(), String> {
    crate::home::may(window.label())?;
    blink(&app).arm(system, on).await
}

#[tauri::command]
pub async fn home_camera_watch(app: AppHandle, window: WebviewWindow, id: u32, video: Channel<InvokeResponseBody>) -> Result<(), String> {
    crate::home::may(window.label())?;
    let label = window.label().to_string();
    let (windows, dir) = (app.clone(), crate::app_dir(&app));
    let viewer = Viewer {
        show: Box::new(move |bytes| video.send(InvokeResponseBody::Raw(bytes)).is_ok()),
        gone: Box::new(move || windows.get_webview_window(&label).is_none()),
        game: Arc::new(move || crate::update::game_now(&dir).is_some()),
    };
    blink(&app).watch(id, viewer).await
}

#[tauri::command]
pub async fn home_camera_stop(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    crate::home::may(window.label())?;
    blink(&app).stop_live().await;
    Ok(())
}

/// Opens Blink's own sign-in page in a window of its own. That window is a remote page with no
/// capability, so it can call nothing here, and it may go nowhere but Blink's sign-in.
#[tauri::command]
pub async fn home_blink_sign_in(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    crate::home::may(window.label())?;
    if !cfg!(windows) {
        return Err("Blink cameras work on Windows only for now.".into());
    }
    if let Some(open) = app.get_webview_window(SIGN_IN_WINDOW) {
        return open.set_focus().map_err(|e| e.to_string());
    }
    let blink = blink(&app);
    let Some(sign_in) = blink.begin_sign_in()? else { return Ok(()) };
    let (url, state, handle) = (sign_in.url(), sign_in.state.clone(), app.clone());
    tauri::WebviewWindowBuilder::new(&app, SIGN_IN_WINDOW, tauri::WebviewUrl::External(url))
        .title("Sign in to Blink")
        .inner_size(460.0, 760.0)
        .center()
        // Nothing of the sign-in page is kept after the window closes.
        .incognito(true)
        .user_agent(BROWSER_AGENT)
        .on_navigation(move |url| match step(url, &state) {
            Step::Show => true,
            Step::Refuse => false,
            Step::Code(code) => {
                let (blink, state, app) = (blink.clone(), state.clone(), handle.clone());
                tauri::async_runtime::spawn(async move {
                    // A failure is kept as the trouble the home view shows.
                    let _ = blink.complete_sign_in(&state, code).await;
                    if let Some(w) = app.get_webview_window(SIGN_IN_WINDOW) {
                        let _ = w.close();
                    }
                });
                false
            }
        })
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .build()
        .map(drop)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn home_blink_sign_out(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    crate::home::may(window.label())?;
    if let Some(open) = app.get_webview_window(SIGN_IN_WINDOW) {
        let _ = open.close();
    }
    blink(&app).sign_out().await
}

#[cfg(test)]
#[path = "blink_tests.rs"]
mod tests;
