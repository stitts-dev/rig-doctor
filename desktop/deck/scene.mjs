// The deck's "Rig Doctor" scene, in the shape VSD Craft keeps its scenes in. Keys are "column,row"
// with row 2 at the top; the three buttons under the screen are column 5.

export const SCENE = "R1GD0C70-DECK-M180-0001-R1GD0CT0RDCK.sdProfile";

/** Where each app is started from: the first Start menu shortcut that exists, or a file. */
export const APPS = [
  { at: "2,1", name: "Discord", icon: "discord", links: ["Discord Inc/Discord.lnk", "Discord.lnk"] },
  { at: "3,1", name: "Chrome", icon: "chrome", links: ["Google Chrome.lnk"] },
  { at: "4,1", name: "Warp", icon: "warp", links: ["Warp.lnk"] },
];

const LIVE = [
  ["0,2", "claude", "Claude"],
  ["1,2", "ping", "Ping"],
  ["2,2", "hw", "GPU / CPU"],
  ["3,2", "panel", "Mini screen"],
  ["4,2", "route", "Best route"],
  ["4,0", "mark", "Lag marker"],
  ["0,1", "mic", "Mic mute"],
  ["1,1", "work", "Work desktop"],
];

/** Windows virtual key codes. */
const PRESSES = [
  ["0,0", "previous", { VKeyCode: 177 }],
  ["1,0", "play", { VKeyCode: 179 }],
  ["2,0", "next", { VKeyCode: 176 }],
  ["3,0", "screenshot", { VKeyCode: 83, KeyCmd: true, KeyShift: true }],
  // The buttons under the screen: the desktop to the left, sound off, the desktop to the right.
  ["5,0", "", { VKeyCode: 37, KeyCmd: true, KeyCtrl: true }],
  ["5,1", "", { VKeyCode: 173 }],
  ["5,2", "", { VKeyCode: 39, KeyCmd: true, KeyCtrl: true }],
];

const NO_KEY = {
  KeyCmd: false, KeyCtrl: false, KeyModifiers: 65536, KeyOption: false, KeyShift: false, NativeCode: -1, QTKeyCode: -1,
  RKeyCmd: false, RKeyCtrl: false, RKeyOption: false, RKeyShift: false, VKeyCode: -1,
};

/** The scene's manifest. `paths` maps an app's name to the file that starts it. */
export function buildScene(paths) {
  const Actions = {};
  const put = (at, Name, UUID, Settings, icon) => {
    const id = String(Object.keys(Actions).length + 1).padStart(12, "0");
    Actions[at] = { ActionID: `r1gd0c70-deck-m180-0001-${id}`, Controller: "Keypad", Name, Settings, State: 0, States: [icon ? { Image: `${icon}.png` } : {}], UUID };
  };
  for (const [at, kind, name] of LIVE) put(at, name, `com.rigdoctor.deck.${kind}`, {});
  for (const { at, name, icon } of APPS) if (paths[name]) put(at, "Open", "com.hotspot.streamdock.system.open", { path: paths[name] }, icon);
  for (const [at, icon, key] of PRESSES) {
    put(at, "Hotkey", "com.hotspot.streamdock.system.hotkey", { Coalesce: true, Hotkeys: [{ ...NO_KEY, ...key }, { ...NO_KEY }, { ...NO_KEY }], hotkeyRadioButtonIndex: 0 }, icon);
  }
  return {
    Actions,
    AppIdentifier: "",
    DeviceModel: "20GBA9901",
    DeviceSerialNumber: "",
    DeviceUUID: "VSDM18",
    Name: "Rig Doctor",
    Pages: { Current: SCENE, Pages: [SCENE] },
    Version: "1.0",
  };
}
