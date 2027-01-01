# Home view and wallpaper first

Date: 2026-12-28. Replaces the 3D scene in `2026-12-21-wallpaper-home-scene-design.md`.

## Why

The 3D home scene looked odd and helped with nothing: small lists at the edges of a large empty
picture, one way in and another way out. The owner wants a home view that can be used, reached from
the desktop, with the globe still what shows first and the app's window kept for testing.

## Decided

- The wallpaper is the main experience. World and Home are one switch in one corner.
- The home view is flat: agents, then devices, the ones to act on first. It works with the mouse alone.
- Devices can be named, and found on request. Never by itself, never during a game.
- A guess is worded as a guess ("Looks like a camera") until the device is named.
- Cameras and lights are named and grouped here. Seeing and controlling them comes later.

## The mini screen and the deck

The wallpaper is where you act, the mini screen is what you glance at, the deck steers both.

- Mini screen: a Home page with the names of the sessions waiting, and counts of devices. It comes up by itself when a session starts to wait, never in a game.
- Deck: all 15 keys stay where they are. Globe goes between World and Home. Holding Claude brings Home up on the mini screen. The mini screen key steps through Home like the other pages.
- The deck has the count, the mini screen has the names, so nothing is on both.

## Approaches considered

| | Trade-off |
|---|---|
| Flat page with one switch (picked) | Plain, readable, everything reachable |
| Keep the 3D scene and add buttons | Labels overlap and the lists stay small |
| Put it in the app's window only | The window is not where the owner looks |

## The builder's calls

- An install used before without the wallpaper keeps it off: "never turned on" and "turned off" left the same trace.
- The window does open on the very first start. An app that shows nothing looks broken.
- Only named devices are saved.
- `home.rs` holds the commands, `devices.rs` the names, `scan.rs` the look round the network.
- The Globe key used to turn the wallpaper on and off. That moves to a hold, since the wallpaper is now always there.
