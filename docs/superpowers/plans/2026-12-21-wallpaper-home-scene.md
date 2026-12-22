# Wallpaper Home Scene Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a badge to the wallpaper that opens a 3D home scene showing the Claude sessions on this PC and the devices on the home network.

**Architecture:** Two backend commands in a new `home.rs` read session files and the OS neighbour table and return name-only records. A new `home-scene.ts` owns its own three.js renderer, cards and hover; `wallpaper.ts` owns the badge, the two Overlays switches, the timers and the switch between globe and scene.

**Tech Stack:** Rust (Tauri 2, `sysinfo` 0.36, `dirs` 6, `serde_json`, new `windows-sys` on Windows), TypeScript, three.js, Vite.

**Spec:** `docs/superpowers/specs/2026-12-21-wallpaper-home-scene-design.md`

## Global Constraints

- No address, hardware address, session name or session text is logged, sent anywhere, or put in a fixture. Fixtures use made-up names and documentation addresses (`192.0.2.x`).
- No new process is started on a refresh (no `arp`, no PowerShell).
- Nothing is asked for or drawn while the desktop is covered (`wallpaper-active` false).
- Mouse only. No keyboard handling.
- Look: black, white lines, no colour, no new drop shadows, text 12px or larger, no letter-spacing on non-uppercase text, motion stopped under `prefers-reduced-motion`.
- Non-Windows: both commands return empty lists.
- Commits: the owner's rule is "commit only when asked". Each task's commit step stages explicit paths and waits for the owner's word; never `git commit -am`.
- Run test and build commands bare (no pipe through `tail`/`head`); the exit code decides.

## Review Focus

1. A session file whose `pid` now belongs to another program: the session must not appear. (Task 1 test `reused_pid_is_dropped`.)
2. A transcript of many megabytes: only its last 64 KB is read, and a cut first line does not break parsing. (Task 1 test `tail_reads_only_the_end`.)
3. A session name containing `<b>` or emoji: shown as text in card, tag and badge. (Task 3 step 4 check.)
4. Sessions or devices change while the scene is open: pieces update in place, the camera and carousel do not reset. (Task 3 test `update_keeps_camera`.)
5. Both Overlays switches off while inside the scene: the scene closes and the globe resumes. (Task 4 step 5 check.)

---

### Task 1: Sessions command

**Files:**
- Create: `desktop/src-tauri/src/home.rs`
- Modify: `desktop/src-tauri/src/lib.rs` (add `mod home;`, register `home::home_agents` beside `wallpaper::wallpaper_satellites` at line 873)

**Interfaces:**
- Produces: command `home_agents() -> Vec<Agent>`, serialised as `{ name: string, project: string, state: "waiting" | "working" | "idle", said: string }`.
- Produces (for tests): `fn agent_from(session: &serde_json::Value, running_since: Option<u64>, now_ms: u64, tail: &str) -> Option<Agent>` and `fn last_said(tail: &str) -> String` and `fn read_tail(path: &Path, max: u64) -> String`.

- [ ] **Step 1: Write failing tests** in `home.rs` `mod tests`:

```rust
fn s(status: &str, updated: u64) -> serde_json::Value {
    serde_json::json!({"pid": 10, "procStart": 5000, "sessionId": "abc", "cwd": "C:/work/sample-app",
        "name": "Docs pass", "status": status, "statusUpdatedAt": updated})
}
const NOW: u64 = 100 * 3_600_000;
#[test] fn busy_is_working() { assert_eq!(agent_from(&s("busy", NOW), Some(5000), NOW, "").unwrap().state, "working"); }
#[test] fn idle_is_waiting() { assert_eq!(agent_from(&s("idle", NOW - 3_600_000), Some(5000), NOW, "").unwrap().state, "waiting"); }
#[test] fn idle_over_12h_is_idle() { assert_eq!(agent_from(&s("idle", NOW - 13 * 3_600_000), Some(5000), NOW, "").unwrap().state, "idle"); }
#[test] fn dead_process_is_dropped() { assert!(agent_from(&s("idle", NOW), None, NOW, "").is_none()); }
#[test] fn reused_pid_is_dropped() { assert!(agent_from(&s("idle", NOW), Some(9_999_000), NOW, "").is_none()); }
#[test] fn missing_field_is_dropped() { assert!(agent_from(&serde_json::json!({"pid": 10}), Some(5000), NOW, "").is_none()); }
#[test] fn nameless_uses_folder() {
    let mut v = s("idle", NOW); v["name"] = serde_json::json!("");
    let a = agent_from(&v, Some(5000), NOW, "").unwrap();
    assert_eq!((a.name.as_str(), a.project.as_str()), ("sample-app", "sample-app"));
}
#[test] fn said_is_last_text_line_stripped() {
    let tail = "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Done.\\n**Want me to `push` it?**\"}]}}\n{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\"}]}}\n";
    assert_eq!(last_said(tail), "Want me to push it?");
}
#[test] fn said_is_cut_to_110() { /* one text line of 300 'x' → 110 chars */ }
#[test] fn said_skips_broken_first_line() { assert_eq!(last_said("xt\":\"cut\"}]}}\n"), ""); }
#[test] fn tail_reads_only_the_end() { /* temp file of 200 KB ending in "END\n": read_tail(path, 65536).len() <= 65536 and ends_with("END\n") */ }
```

- [ ] **Step 2:** Run `cargo test home` in `desktop/src-tauri`. Expected: fails to compile (functions missing).
- [ ] **Step 3: Implement.** `procStart` is in milliseconds or seconds: compare with `sysinfo` `Process::start_time()` (seconds) allowing 2 s of difference after normalising; confirm the unit against one real file before fixing it. `waiting` when `status == "idle"` and `now_ms - statusUpdatedAt <= 12 h`; `working` when `"busy"`; `idle` otherwise. `said`: last non-empty line of the last text block of the last assistant entry that has text; strip `*`, `` ` `` and a leading `- `; cut to 110 chars. `home_agents` reads `dirs::home_dir()/.claude/sessions/*.json`, finds the transcript at `.claude/projects/*/<sessionId>.jsonl`, and reads its tail only for waiting sessions. Any read or parse failure skips that session.
- [ ] **Step 4:** Run `cargo test home`. Expected: `test result: ok`.
- [ ] **Step 5: Commit** (on the owner's word): `git add desktop/src-tauri/src/home.rs desktop/src-tauri/src/lib.rs`.

### Task 2: Devices command

**Files:**
- Modify: `desktop/src-tauri/src/home.rs`, `desktop/src-tauri/src/lib.rs` (register `home::home_devices`), `desktop/src-tauri/Cargo.toml` (under `[target.'cfg(windows)'.dependencies]`: `windows-sys` with features `Win32_NetworkManagement_IpHelper`, `Win32_Networking_WinSock`, `Win32_Foundation`, `Win32_NetworkManagement_Ndis`)

**Interfaces:**
- Produces: command `home_devices() -> Vec<Device>`, serialised as `{ name: string, self: boolean, router: boolean, named: boolean }` (Rust field `is_self`, `#[serde(rename = "self")]`).
- Produces (for tests): `struct Neighbour { ip: Ipv4Addr, mac: [u8; 6], reachable: bool }` and `fn devices_from(me: &str, gateway: Option<Ipv4Addr>, rows: &[Neighbour], name_of: &dyn Fn(Ipv4Addr) -> Option<String>) -> Vec<Device>`.

- [ ] **Step 1: Write failing tests:**

```rust
fn n(last: u8, mac0: u8, ok: bool) -> Neighbour { Neighbour { ip: Ipv4Addr::new(192, 0, 2, last), mac: [mac0, 0, 0x5e, 1, 2, 3], reachable: ok } }
#[test] fn this_pc_is_first_and_self() { let d = devices_from("SAMPLE-PC", None, &[], &|_| None); assert_eq!(d.len(), 1); assert!(d[0].is_self && d[0].name == "SAMPLE-PC"); }
#[test] fn gateway_is_router() { let d = devices_from("PC", Some(Ipv4Addr::new(192,0,2,1)), &[n(1, 2, true)], &|_| None); assert!(d[1].router && d[1].named && d[1].name == "Router"); }
#[test] fn unnamed_uses_last_octet_only() { let d = devices_from("PC", None, &[n(42, 2, true)], &|_| None); assert_eq!(d[1].name, "Device .42"); assert!(!d[1].named); }
#[test] fn name_drops_domain() { let d = devices_from("PC", None, &[n(7, 2, true)], &|_| Some("sample-tv.lan".into())); assert_eq!(d[1].name, "sample-tv"); }
#[test] fn multicast_broadcast_and_stale_are_left_out() {
    let rows = [n(9, 0x01, true), Neighbour { ip: Ipv4Addr::new(192,0,2,255), mac: [0xff; 6], reachable: true }, Neighbour { ip: Ipv4Addr::new(192,0,2,8), mac: [0; 6], reachable: true }, n(10, 2, false)];
    assert_eq!(devices_from("PC", None, &rows, &|_| None).len(), 1);
}
#[test] fn no_address_in_output() { let d = devices_from("PC", None, &[n(42, 2, true)], &|_| None); assert!(!serde_json::to_string(&d).unwrap().contains("192.0.2")); }
```

- [ ] **Step 2:** Run `cargo test home`. Expected: compile failure.
- [ ] **Step 3: Implement.** Windows: `GetBestInterfaceEx`/`GetIpForwardTable2` for the default route's interface and next hop, `GetIpNetTable2(AF_INET)` filtered to that interface, `reachable` = state Reachable, Stale, Delay or Probe. Left out: multicast MAC (lowest bit of first byte set), all-`ff`, all-zero. Names: reverse lookup on a worker thread with a 300 ms limit, results (including failures) kept in a process-wide map for the app's life. This PC's name from the `COMPUTERNAME` environment variable. Other platforms: `Vec::new()`.
- [ ] **Step 4:** Run `cargo test home`. Expected: `test result: ok`.
- [ ] **Step 5: Commit** (on the owner's word): the three files above plus `Cargo.lock`.

### Task 3: The scene module

**Files:**
- Create: `desktop/src/home-scene.ts`
- Reference (do not import): `desktop/src/proto-home.ts`, `desktop/proto-home.html` for shapes, sizes and card styles.
- Modify: `desktop/wallpaper.html` (styles for `.hs-card`, `.hs-row`, `.hs-tag`, `.hs-back`, taken from the prototype's rails and tags; add them to the reduced-motion rule)

**Interfaces:**
- Consumes: `Agent`, `Device` shapes from Tasks 1 and 2.
- Produces:

```ts
export interface Agent { name: string; project: string; state: "waiting" | "working" | "idle"; said: string }
export interface Device { name: string; self: boolean; router: boolean; named: boolean }
export class HomeScene {
  constructor(el: HTMLElement, onBack: () => void);   // builds renderer, cards and Back button inside el
  update(agents: Agent[], devices: Device[], show: { agents: boolean; devices: boolean; said: boolean }): void;
  setActive(on: boolean): void;                       // starts or stops its draw loop
}
export const MAX_AGENTS = 12, MAX_DEVICES = 24;
export function shown<T>(all: T[], max: number): { list: T[]; more: number };
export function order(agents: Agent[]): Agent[];      // waiting, working, idle; stable within each
```

- [ ] **Step 1:** There is no TS test runner in `desktop/` (check `package.json`; if one exists, use it). Put the two pure helpers under test by a `node --test` file only if a runner exists; otherwise verify them in Step 4 and keep them pure.
- [ ] **Step 2: Implement `HomeScene`** from the prototype, with these differences: data arrives through `update`, which matches pieces by name and adds, removes and restyles them without touching the camera, controls or carousel angle (`update_keeps_camera`); `idle` sessions are outlined at 0.3 like the prototype's idle; over the limits the cards end with a `+N more` row; the `said` line shows only when `show.said`; a card and its pieces are absent when its `show` flag is false; all names go in with `textContent` or the existing `esc`; pulses and sparks stop under reduced motion; hover highlight eases over 450 ms like the globe's.
- [ ] **Step 3:** Run `pnpm exec tsc --noEmit` in `desktop`. Expected: exit 0.
- [ ] **Step 4:** In the vite dev server, load a scratch page that feeds `update` twice with made-up data (a name `<b>x</b> 🚀`, 14 agents, then 3). Expected: name shown literally, `+2 more` row, second update leaves the camera where it was dragged to. Delete the scratch page.
- [ ] **Step 5: Commit** (on the owner's word): `desktop/src/home-scene.ts desktop/wallpaper.html`.

### Task 4: Badge, switches and wiring

**Files:**
- Modify: `desktop/src/wallpaper.ts`, `desktop/wallpaper.html` (a `#home` container, a `#badge` button bottom left above the region card's corner, styled like `.wp-handle`)
- Delete: `desktop/proto-home.html`, `desktop/src/proto-home.ts`, `.claude/launch.json` entry only if nothing else uses it

**Interfaces:**
- Consumes: `HomeScene`, `Agent`, `Device`, commands `home_agents`, `home_devices`.

- [ ] **Step 1:** Add three switches to `SWITCHES`/`LAYER_NAMES`/`prefs`: `agents` "Agents", `devices` "Home network", `said` "What agents said", all default `true`. They are page switches like `route`, not `GlobeExtras` layers; keep the `PREFS` key.
- [ ] **Step 2:** In `setActive(true)`: ask `home_agents` now and every `REFRESH_MS` (15 s), `home_devices` now and every 60 s, each only if its switch is on; failures keep the last list. In `setActive(false)`: stop both and `scene?.setActive(false)`.
- [ ] **Step 3:** Badge text, exactly: waiting > 0 → `N agent(s) waiting on you`; else working > 0 → `N agent(s) working`; else no agent part. Device part `M device(s) at home`. Parts joined with ` · `. No parts → badge hidden.
- [ ] **Step 4:** Click on the badge: create `HomeScene` on first use; `globe.flyTo(home.lat, home.lng, 0.12, 1300, 0)` when `home` is known, else no fly; add class `in` to `body` (globe fades, scene fades in, as in the prototype); after the fly, `globe.setPaused(true)`, `extras.setActive(false)`, `scene.setActive(true)`. Back (the scene's button, and a menu row "Back to the world" shown only while inside) reverses it and flies to `1.6, 1300, 16`.
- [ ] **Step 5:** Turning both `agents` and `devices` off while inside runs Back. Check by hand.
- [ ] **Step 6:** Run `pnpm exec tsc --noEmit` and `cargo test` in their folders. Expected: exit 0, `test result: ok`.
- [ ] **Step 7: Commit** (on the owner's word).

### Task 5: Release build and on-screen check

- [ ] **Step 1:** `pnpm tauri build --bundles nsis` in `desktop`, bare. Expected: exit 0; `dist` holds no prototype page.
- [ ] **Step 2 (needs the owner's go-ahead: restarts the app and moves the mouse, never during a match):** install with `desktop/src-tauri/target/wptest/inst.ps1` through the terminal tab.
- [ ] **Step 3:** On screen: badge counts match the Claude app's sidebar; dive and return; hover a row and a piece; each new switch; graphics use in the world view no higher than before (about 11.6% on) and inside the scene no higher than the world view.
