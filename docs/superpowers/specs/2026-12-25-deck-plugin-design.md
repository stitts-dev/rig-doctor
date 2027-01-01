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
| Live | Claude | Network | Hardware | Mini screen | Best route |
| Work | Mic mute | Work desktop | Split | Focus | Grid |
| Tools | Clip | Match | Globe wallpaper | Screenshot | Put back |
| Buttons | Desktop left | All desktops | Desktop right | | |

Changed by the owner after using it: no app launchers, no media keys (the keyboard below the deck has them), no lag marker, and no key repeats what the mini screen shows.

## Live keys

Each key is an icon with a word or two under it. Grey means off or nothing to show; a white key wants attention. A hold is 600 ms or longer.

| Key | Shows | Press | Hold |
|---|---|---|---|
| Claude | Sessions waiting, or working; white when one starts waiting, until pressed or answered | Opens Claude | Mini screen shows Home, with the names |
| Network | White with "Spike", "Lost" or "Offline" | Panel shows Network | - |
| Hardware | White with "GPU hot" at 85 °C | Panel shows Hardware | - |
| Mini screen | "Auto" or "Held" | Next page, held | Back to Auto |
| Best route | The path that measures faster in match logs | Pings the path in use, shown for 10 s | Opens Rig Doctor |
| Mic mute | "Live"; white with "Muted" | Mutes every microphone, or gives back the ones it muted | - |
| Work desktop | The Windows desktop that is up | Goes to "Code" (made the first time) and starts the `work` programs in `deck.json` that are not running; from there, goes back | - |
| Split, Focus, Grid | - | Last two windows side by side; last one large with up to three stacked; all in even rows | - |
| Put back | - | Undoes the last arrangement | - |
| Clip | "Clips off", "Save clip", "Saved" | Starts NVIDIA Instant Replay when it is off, else saves a clip | Stops it |
| Match | Game time, K/D/A, CS per minute, from League's Live Client Data API | Opens Rig Doctor | - |
| Globe wallpaper | "World" or "Home", the view the desktop is on; "Globe off" | Goes to the other view, or turns the wallpaper on | Turns it off |

- Arranging takes the windows on the screen in use, last used first. It never brings one to the front, and leaves alone anything that fills the screen (a game, a video) and windows running as administrator.
- Spike **[call]**: last reply is 30 ms or more above the one-minute average.
- **Change from the conversation:** a full direct-vs-relay test has to switch the tunnel, which raises the Windows admin prompt. So Best route never runs one. It shows the verdict from matches already logged, and a press only pings the current path.
- A held page still gives way to the panel's own problem pages (offline, GPU hot). A hold is not kept across an app restart.
- Instant Replay starts when a game opens and stops when it closes (`auto_clip` in `deck.json`). Stopping it by hand mid-game stays stopped until the next game.

## How it connects

VSD Craft runs the plugin's page, which polls Rig Doctor once a second on `127.0.0.1:47616` and draws the keys.

- The listener starts only when `deck.json` exists in the app's data folder. The install script makes it, so players without a deck never get an open port.
- Every request needs the random token from `deck.json`. A website open in a browser can reach localhost, so without the token it gets 403 and nothing happens.
- Replies hold no IP address, session name or session text: only counts and measurements.
- No route can switch the tunnel.
- Rig Doctor closed or the numbers stale: dashes, never old numbers. Reconnects by itself.

## Look

Black key, white line icons, grey #7a7a7a when off, inverted for alerts. No other colour. Static icons for the app and media keys match.

## Install

A script, run by the owner: closes nothing itself, refuses while VSD Craft runs, backs up the profiles folder first, adds the plugin and one new scene, and touches no existing scene. `--dry-run` prints what it would write. `--remove` takes both out again.

## Not in this version

Match, Clip, Wallpaper, automatic scene change on game start, Game and Work modes, Queue pop, relay on/off, light bars, an installer for other players.
