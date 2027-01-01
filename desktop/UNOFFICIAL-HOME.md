# Unofficial home devices

A build option that lets Rig Doctor's home view reach devices through a maker's cloud. It is off in
every released build.

Right now it covers Blink cameras: the list, pictures, arm and disarm, and live view, in a Cameras
card on the home view. The card has its own switch in Home's menu; off, nothing is asked of Blink.

- Every picture starts hidden. All are hidden again, and live view stops, when Home closes or can't
  be seen, on signing out, and 5 minutes after the last press on the card.
- Nothing about cameras goes to the mini screen or the deck.

## Before you turn it on

- It uses Blink's cloud **without Blink's approval**. Blink publishes no API for this.
- **It can break at any time**, whenever Blink changes something.
- **Blink may restrict your account** for using it. That risk is yours.

## Build with it

From `desktop/`, on Windows:

```sh
pnpm install --frozen-lockfile
pnpm tauri build --features unofficial-home
```

For development: `pnpm tauri dev --features unofficial-home`.

A build with it has the same name and version as a release, so an in-app update replaces it with a
build that does not have it.

## What it does with your account

- You sign in on Blink's own page, in a window of its own. The app never sees your password.
- It keeps the refresh token and a made-up hardware id in Windows Credential Manager, under
  `RigDoctor.Blink`, and nothing else. Signing out removes them. It does not tell Blink to end the
  session.
- The app asks Blink nothing on a timer of its own. The home view asks for the list only while it is
  open and can be seen, at most once a minute and when the app says it changed.
  During a live view it keeps the connection and Blink's command alive, for at most 5 minutes.
- It stops when Blink refuses it, and waits longer after each other failure.
- Certificates are always checked, including the live video server's.

## Checks

```sh
cd desktop/src-tauri
cargo test --locked --features unofficial-home
```

The tests use a fake cloud on your own PC and never contact Blink.
`tests/unofficial_home_stays_off.rs` fails if the feature gets into the default features or the
release workflow.

The card is checked against sample cameras in a plain browser, without Blink: from `desktop/`, run
`pnpm dev`, then `node qa/cameras-check.cjs` (needs Playwright and Google Chrome).

## Credit

What is known of Blink's private API comes from [blinkpy](https://github.com/fronzbot/blinkpy)
(MIT licence). No blinkpy code is included or run.
