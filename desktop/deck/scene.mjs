// The deck's "Rig Doctor" scene, in the shape VSD Craft keeps its scenes in. Keys are "column,row"
// with row 2 at the top; the three buttons under the screen are column 5.

export const SCENE = "R1GD0C70-DECK-M180-0001-R1GD0CT0RDCK.sdProfile";

const LIVE = [
  // What the mini screen shows.
  ["0,2", "match", "Match"],
  ["1,2", "globe", "Globe wallpaper"],
  ["2,2", "route", "Best route"],
  ["3,2", "hw", "GPU / CPU"],
  ["4,2", "power", "Power"],
  // Windows and desktops. In Tarkov, the map: Map, Extracts, Zoom, Previous, Next.
  ["0,1", "work", "Work desktop"],
  ["1,1", "undo", "Put windows back"],
  ["2,1", "split", "Split windows"],
  ["3,1", "main", "Focus window"],
  ["4,1", "grid", "Window grid"],
  // Moving between the mini screen's pages, then what goes over or records the game.
  ["0,0", "back", "Back"],
  ["1,0", "panel", "Mini screen"],
  ["2,0", "overlay", "Overlay"],
  ["3,0", "clip", "Clip"],
  // Not a pressed Win+Shift+S: League keeps shortcuts pressed by a program from reaching Windows.
  ["4,0", "snip", "Snip", "screenshot"],
];

/** Windows virtual key codes. */
const PRESSES = [
  // The buttons under the screen: the desktop to the left, all of them (Win+Tab), the one to the right.
  ["5,0", { VKeyCode: 37, KeyCmd: true, KeyCtrl: true }],
  ["5,1", { VKeyCode: 9, KeyCmd: true }],
  ["5,2", { VKeyCode: 39, KeyCmd: true, KeyCtrl: true }],
];

const NO_KEY = {
  KeyCmd: false, KeyCtrl: false, KeyModifiers: 65536, KeyOption: false, KeyShift: false, NativeCode: -1, QTKeyCode: -1,
  RKeyCmd: false, RKeyCtrl: false, RKeyOption: false, RKeyShift: false, VKeyCode: -1,
};

/** The scene's manifest. */
export function buildScene() {
  const Actions = {};
  const put = (at, Name, UUID, Settings, icon) => {
    const id = String(Object.keys(Actions).length + 1).padStart(12, "0");
    Actions[at] = { ActionID: `r1gd0c70-deck-m180-0001-${id}`, Controller: "Keypad", Name, Settings, State: 0, States: [icon ? { Image: `${icon}.png` } : {}], UUID };
  };
  for (const [at, kind, name, icon] of LIVE) put(at, name, `com.rigdoctor.deck.${kind}`, {}, icon);
  for (const [at, key] of PRESSES) {
    put(at, "Hotkey", "com.hotspot.streamdock.system.hotkey", { Coalesce: true, Hotkeys: [{ ...NO_KEY, ...key }, { ...NO_KEY }, { ...NO_KEY }], hotkeyRadioButtonIndex: 0 });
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
