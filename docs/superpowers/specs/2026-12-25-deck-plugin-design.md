# Deck plugin design

Approved in conversation 2026-12-25 (approach A, six live keys). Items marked **[call]** are the author's, not the owner's.

## Why

The owner has a VSD Inside M18 deck (USB 5548:1000; 15 screen keys in 5x3, three plain buttons below) beside the mini screen running the Rig Doctor panel. The panel has no touch, so nothing can steer it. The deck becomes the controls and the panel the readout. Built for the owner's desk first, kept shippable.

## Approaches

| | Trade-off |
|---|---|
| **A. A plugin inside VSD Craft (picked)** | Live keys, stock actions keep working; VSD Craft must be running |
| B. Stock VSD Craft actions only | Quickest, no live data |
| C. Rig Doctor drives the deck over USB | Full control, but replaces VSD Craft and means rebuilding media, hotkeys and an editor |

## Layout: scene "Rig Doctor"

| | 1 | 2 | 3 | 4 | 5 |
|---|---|---|---|---|---|
| Live | Claude | Ping | GPU / CPU | Mini screen | Best route |
| Apps | Mic mute | Work desktop | Discord | Chrome | Warp |
| Tools | Clip | Match | Globe wallpaper | Screenshot | Lag marker |
| Buttons | Desktop left | All desktops | Desktop right | | |

No game launchers, and no media keys: the keyboard below the deck has them (owner). **[call]** Lag marker takes the bottom-right corner, so it can be found by feel mid-game. Lock PC is dropped (Win+L does it). Opening Rig Doctor is a hold on Best route.

## Live keys

A hold is 600 ms or longer. **[call]** No key repeats what the mini screen shows (owner, after seeing it on the desk).

| Key | Shows | Press | Hold |
|---|---|---|---|
| Claude | Count waiting, or working when none wait; white key when a session starts waiting, until pressed or answered | Opens Claude | - |
| Ping | "Network"; white with "Spike", "Lost" or "Off" when something is wrong | Panel shows Network | - |
| GPU / CPU | "Hardware"; white with "Hot" at 85 °C | Panel shows Hardware | - |
| Mini screen | "Auto" or "Held" | Next page, held | Back to Auto |
| Best route | Path that measures faster in match logs, or "Not enough matches" | Light ping check of the path in use, shown for 10 s | Opens Rig Doctor |
| Mic mute | "On"; white with "Muted" | Mutes every microphone, or gives back the ones it muted | - |
| Work desktop | The Windows desktop that is up | Goes to "Code" (made the first time) and starts the `work` programs in `deck.json` that are not running; from there, goes back | - |
| Clip | "Off", "Save", then "Saved" | Starts NVIDIA Instant Replay when it is off, else saves a clip | Stops Instant Replay |
| Match | Game time, K/D/A, CS per minute, from League's Live Client Data API | Opens Rig Doctor | - |
| Globe wallpaper | "On" or "Off" | Turns it on or off | - |
| Lag marker | "Mark lag", then "Marked h:mm" for 5 s | Saves the last 2 minutes of ping, and a clip when Instant Replay is on | Opens the folder of marks |

- Spike **[call]**: last reply is 30 ms or more above the one-minute average.
- **Change from the conversation:** a full direct-vs-relay test has to switch the tunnel, which raises the Windows admin prompt. So Best route never runs one. It shows the verdict from matches already logged, and a press only pings the current path.
- A held page still gives way to the panel's own problem pages (offline, GPU hot). A hold is not kept across an app restart.
- Instant Replay starts when a game opens and stops when it closes (`auto_clip` in `deck.json`). Stopping it by hand mid-game stays stopped until the next game.
- A lag mark is one JSON line in `lag-marks.jsonl` in the app's data folder: time, game, ping history, jitter, loss, in-game numbers, GPU, CPU. No addresses.

## How it connects

VSD Craft runs the plugin's page, which polls Rig Doctor once a second on `127.0.0.1:47616` and draws the keys.

- The listener starts only when `deck.json` exists in the app's data folder. The install script makes it, so players without a deck never get an open port.
- Every request needs the random token from `deck.json`. A website open in a browser can reach localhost, so without the token it gets 403 and nothing happens.
- Replies hold no IP address, session name or session text: only counts and measurements.
- No route can switch the tunnel.
- Rig Doctor closed or the numbers stale: dashes, never old numbers. Reconnects by itself.

## Look

Black key, white ink, grey #7a7a7a for labels, inverted for alerts. No other colour. Static icons for the app and media keys match.

## Install

A script, run by the owner: closes nothing itself, refuses while VSD Craft runs, backs up the profiles folder first, adds the plugin and one new scene, and touches no existing scene. `--dry-run` prints what it would write. `--remove` takes both out again.

## Not in this version

Match, Clip, Wallpaper, automatic scene change on game start, Game and Work modes, Queue pop, relay on/off, light bars, an installer for other players.
