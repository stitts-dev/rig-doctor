# Deck Plugin Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Six live Rig Doctor keys plus app and media keys on the VSD Inside M18 deck, able to steer the mini-screen panel.

**Architecture:** A new `deck.rs` serves a token-guarded loopback HTTP listener that reads the panel's existing snapshot. A plain HTML plugin run by VSD Craft polls it, draws keys on a canvas and sends presses back. A Node script installs the plugin and one generated scene.

**Tech Stack:** Rust std `TcpListener` (no new crate), TypeScript panel page, plain JS plugin (WebSocket and canvas from VSD Craft's built-in browser), Node `node:test`.

**Spec:** `docs/superpowers/specs/2026-12-25-deck-plugin-design.md`

## Global Constraints

- Bind `127.0.0.1:47616` only, and only when `<app data>/deck.json` exists: `{"port":47616,"token":"<32 hex bytes>"}`.
- No reply contains an IP address, session name or session text. Nothing here calls `route_auto`, `relay_up`, `relay_down` or `relay_connect`.
- No new crate or npm dependency.
- Panel and page keys never take focus. Only Claude, "open Rig Doctor" and "open marks" may.
- Colours: `#000`, `#fff`, `#7a7a7a`.
- Hold is 600 ms. Spike is `last_ms >= avg_ms + 30`. GPU hot is 85 °C.
- Work on branch `desktop/deck-plugin`, cut from `origin/main`. Leave the untracked `target-guard/`, `target-next/` and `sh.exe.stackdump` alone.
- Commit steps stage explicit paths and wait for the owner's word. Never `git commit -am`.
- Run tests bare; the exit code decides.

## Review Focus

1. A website calls the port without the token: 403, no effect. (Task 2 `request_without_token_does_nothing`.)
2. A client connects and sends nothing, or sends a huge header: dropped after 2 s or 8 KB, and other requests still work. (Task 2 `silent_client_does_not_block`.)
3. Rig Doctor closes while the deck is up: keys go to dashes within 3 s and recover. (Task 4 `failed_poll_shows_dashes`.)
4. No mini screen plugged in, so the sampler is idle: dashes, not zeros. (Task 2 `stale_snapshot_has_no_numbers`.)
5. The installer runs twice, or while VSD Craft is open: one scene, or a refusal with nothing written. (Task 5 tests.)

---

### Task 1: Panel pages can be held

**Files:** Modify `desktop/src-tauri/src/panel.rs`, `desktop/src/panel.ts`

**Interfaces - Produces:**
- `pub enum Page { Clock, Net, Sys }` (serde lowercase), `Page::next(self) -> Page` in the order Clock, Net, Sys, Clock
- `Panel.hold: Mutex<Option<Page>>`, `Panel.shown: Mutex<Page>`
- `Snapshot.hold: Option<Page>`
- `pub fn read(panel: &Panel) -> Result<Snapshot, String>`: the snapshot with `age_ms` and `hold` filled in
- `panel_snapshot(app, shown: Option<Page>)`: stores `shown`, then uses `read`

- [ ] **Step 1:** Test `page_next_cycles`: Clock→Net→Sys→Clock. Test `read_carries_the_hold`: set `hold` to `Some(Net)`, `read` returns it; serialised it is `"net"`.
- [ ] **Step 2:** `cargo test --locked panel::` in `desktop/src-tauri`. Expect a compile failure.
- [ ] **Step 3:** Implement. In `panel.ts`, send `shown` with each `panel_snapshot`; in `advance`, the order is problem page, then `snap.hold`, then rotation. While held, the footer note reads "Held" unless a problem note is showing.
- [ ] **Step 4:** Same tests pass; `pnpm build` in `desktop` exits 0.
- [ ] **Step 5:** Commit `desktop: panel pages can be held`.

### Task 2: The deck listener

**Files:** Create `desktop/src-tauri/src/deck.rs`. Modify `lib.rs` (`mod deck;`, `deck::start(app.handle())` after `panel::start`), `home.rs` (`agents` becomes `pub(crate)`).

**Interfaces - Consumes:** Task 1's `Panel`, `Page`, `panel::read`. **Produces:**

| Request | Does |
|---|---|
| `GET /state` | the state below |
| `POST /panel/net`, `/panel/sys` | hold that page |
| `POST /panel/next` | hold `shown.next()` |
| `POST /panel/auto` | clear the hold |
| `POST /claude`, `/open`, `/marks` | open Claude, Rig Doctor, the marks folder |
| `POST /check`, `/mark` | Task 3 |
| `OPTIONS *` | 204, allowing header `X-Rig-Doctor-Token` and methods GET, POST |

```json
{"ok":true,
 "ping":{"ms":17,"online":true,"alert":false},
 "hw":{"gpu_c":34,"cpu_pct":10,"hot":false},
 "panel":{"page":"clock","held":false},
 "claude":{"waiting":1,"working":2},
 "route":{"best":"direct","enough":true}}
```

`ping` and `hw` are null when `age_ms > 5000`; `ping.ms` is null for a lost echo.

- `trait Host { fn state(&self) -> serde_json::Value; fn act(&self, path: &str) -> Option<Result<serde_json::Value, String>>; }`: `None` is 404, `Err` is 500 with `{"ok":false,"error":...}`. The app implements it; tests use a fake that records calls.
- `pub fn serve(listener: TcpListener, token: String, host: Arc<dyn Host>)`
- `pub fn state_of(snap: &Snapshot, shown: Page, claude: (usize, usize), race: Option<&MatchRace>) -> Value`

- [ ] **Step 1:** Tests, against `serve` on port 0:
  - `request_without_token_does_nothing`: missing and wrong token both give 403 and the fake records no call
  - `state_needs_token_and_returns_json`: 200 with `Access-Control-Allow-Origin: *`
  - `unknown_path_is_404`
  - `silent_client_does_not_block`: open a socket, send nothing, and a second request answers within 1 s
  - `oversized_header_is_dropped`: 9 KB of header closes the connection
  - `stale_snapshot_has_no_numbers`: `age_ms: 6000` gives `ping` and `hw` null
  - `spike_and_loss_alert`: last 60 / avg 25 alerts, 54 / 25 does not, `last_ms: None` alerts
  - `state_holds_no_address`: a snapshot targeting `192.0.2.1` serialises without that text
- [ ] **Step 2:** `cargo test --locked deck::` fails.
- [ ] **Step 3:** Implement. One thread per connection, 2 s read and write timeouts, 8 KB cap, `Connection: close`. Cache Claude counts for 5 s and the match race for 60 s. `start` returns quietly without `deck.json`; a failed bind is one `eprintln!`. `/open` calls `wallpaper::wallpaper_open_app`.
- [ ] **Step 4:** `/claude`: Claude is a Store-style package here and has no plain `claude:` registry entry. Find its app ID with `Get-StartApps`, then start `explorer.exe shell:AppsFolder\<id>`, looking the ID up at press time rather than hard-coding it. Verify by hand that it opens.
- [ ] **Step 5:** Tests pass, and `cargo clippy --locked --all-targets -- -D warnings` is clean.
- [ ] **Step 6:** Commit `desktop: loopback listener for a deck`.

### Task 3: Lag marks and the route check

**Files:** Modify `deck.rs`

**Interfaces - Produces:**
- `pub fn mark(dir: &Path, snap: &Snapshot, at_ms: u64) -> Result<(), String>` appends to `lag-marks.jsonl`
- `POST /mark` → `{"ok":true,"at":<unix ms>}`; `POST /check` → `{"ok":true,"path":"direct","ms":31.0}` from `route_auto::check_blocking(dir, &[], 5, 0, None)`

- [ ] **Step 1:** Tests: `mark_appends_one_line_each` (two marks, two parseable lines holding `at`, `game`, `history`, `jitter_ms`, `loss_pct`, `ingame`, `gpu`, `cpu_pct`); `mark_leaves_out_the_address`; `mark_refuses_stale_numbers` (`age_ms: 6000` gives Err and no file).
- [ ] **Step 2:** They fail.
- [ ] **Step 3:** Implement. A second `/check` while one runs returns the error "Already checking".
- [ ] **Step 4:** Full `cargo test --locked` passes.
- [ ] **Step 5:** Commit `desktop: lag marks and path check for the deck`.

### Task 4: The plugin

**Files:** Create in `desktop/deck/com.rigdoctor.deck.sdPlugin/`: `manifest.json`, `index.html`, `keys.js` (pure), `plugin.js` (socket, polling, canvas), `icons/`. Test: `desktop/deck/test/keys.test.mjs`.

**Interfaces - Consumes:** Task 2 and 3 routes. **Produces:**
- Action IDs `com.rigdoctor.deck.` + `claude`, `ping`, `hw`, `panel`, `route`, `mark`
- `face(kind, state, local) -> { label, value, sub, invert }`, `state` null when the poll failed
- `action(kind, heldMs) -> string | null`, the path to POST
- Reads `window.RIG_DOCTOR = {port, token}` from `config.js`, written by the installer and git-ignored

- [ ] **Step 1:** Tests:
  - `failed_poll_shows_dashes`: every kind with `state = null` has value `–` and `invert: false`, except `mark`, which keeps "Mark lag"
  - `faces`: ping 17 → `17`; offline → `OFF`, inverted; hw → `34°` with sub `CPU 10%`; claude waiting 1 → inverted; route `enough: false` → "Not enough matches"
  - `actions`: ping → `/panel/net`; panel 599 ms → `/panel/next`, 600 ms → `/panel/auto`; route 600 → `/open`; mark 600 → `/marks`
- [ ] **Step 2:** `node --test desktop/deck/test/` fails.
- [ ] **Step 3:** Implement `keys.js` as a classic script that also exports for Node, then `plugin.js`: VSD Craft calls `connectElgatoStreamDeckSocket(port, uuid, registerEvent, info)`. Track keys by `context` on `willAppear` and `willDisappear`; poll once a second with a 2 s timeout only while a key is visible; draw at 144x144; send `setImage` only when the face changed; `showAlert` when a POST fails.
- [ ] **Step 4:** Tests pass.
- [ ] **Step 5:** Commit `desktop: deck plugin for VSD Craft`.

### Task 5: Scene and installer

**Files:** Create `desktop/deck/scene.mjs`, `desktop/deck/install.mjs`. Test: `desktop/deck/test/install.test.mjs`.

**Interfaces - Produces:** `buildScene(apps) -> manifest object`; `install({dockDir, appDir, apps, running, dryRun})`; `remove({dockDir, appDir})`. CLI flags `--dry-run`, `--remove`.

Scene facts, read from the stock M18 scenes:
- Folder `profiles/<ID>.sdProfile/manifest.json`; `DeviceUUID` is `VSDM18`, `DeviceModel` `20GBA9901`, `Version` `1.0`.
- Action keys are `"col,row"` with **row 2 at the top**. The three lower buttons are taken to be `5,0`, `5,1`, `5,2`; their left-to-right order is not known yet (Task 6 step 4).
- App keys use `com.hotspot.streamdock.system.open` with `Settings.path`. Media and screenshot use `com.hotspot.streamdock.system.hotkey` with `VKeyCode`: previous 177, play 179, next 176, mute 173, volume down 174, up 175, screenshot Win+Shift+83. Copy the full hotkey object shape from a stock scene.

- [ ] **Step 1:** Tests on a temp folder: `scene_places_every_key` (Claude `0,2`, Best route `4,2`, League `0,1`, Lag marker `4,0`, 18 actions); `refuses_while_running` (nothing written); `backs_up_then_adds_one_scene` (existing scenes byte-identical); `second_run_keeps_one_scene_and_token`; `dry_run_writes_nothing`; `remove_restores_the_folder_listing`; `missing_app_is_left_empty_and_reported`.
- [ ] **Step 2:** They fail.
- [ ] **Step 3:** Implement. Use a fixed scene ID so a rerun replaces it. Resolve app paths from Start menu shortcuts. Backup goes to `StreamDock/profiles-backup-<timestamp>`.
- [ ] **Step 4:** Tests pass. Add `node --test deck/test/` to `desktop-ci.yml`.
- [ ] **Step 5:** Commit `desktop: deck scene and installer`.

### Task 6: On the real deck

- [ ] **Step 1:** Run `node desktop/deck/install.mjs --dry-run` and show the owner the output. **Wait for a yes.**
- [ ] **Step 2 (owner):** Quit VSD Craft from its tray icon.
- [ ] **Step 3:** Install, build Rig Doctor, and agree with the owner when to swap out the running copy: single-instance and the port both allow only one.
- [ ] **Step 4 (owner):** Open VSD Craft and pick the "Rig Doctor" scene. Press each key once and each lower button left to right. Fix the button order or media codes if any differ.
- [ ] **Step 5:** Check: page keys move the panel within 2 s without taking focus from a fullscreen game; closing Rig Doctor gives dashes within 3 s; a lag mark appears in the file.
- [ ] **Step 6:** Add the deck to `desktop/PRODUCT.md` under Operating Context. Commit `docs: deck keys`.
