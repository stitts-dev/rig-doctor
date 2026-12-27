// The deck's "Rig Doctor" scene, in the shape VSD Craft keeps its scenes in. Keys are "column,row"
// with row 2 at the top; the three buttons under the screen are column 5.

export const SCENE = "R1GD0C70-DECK-M180-0001-R1GD0CT0RDCK.sdProfile";

const LIVE = [
  ["0,2", "power", "Power"],
  ["1,2", "hw", "GPU / CPU"],
  ["2,2", "back", "Back"],
  ["3,2", "panel", "Mini screen"],
  ["4,2", "route", "Best route"],
  ["0,1", "overlay", "Overlay"],
  ["1,1", "work", "Work desktop"],
  ["2,1", "split", "Split windows"],
  ["3,1", "main", "Focus window"],
  ["4,1", "grid", "Window grid"],
  ["4,0", "undo", "Put windows back"],
  ["0,0", "clip", "Clip"],
  ["1,0", "match", "Match"],
  ["2,0", "globe", "Globe wallpaper"],
];

/** Windows virtual key codes. */
const PRESSES = [
  ["3,0", "screenshot", { VKeyCode: 83, KeyCmd: true, KeyShift: true }],
  // The buttons under the screen: the desktop to the left, all of them (Win+Tab), the one to the right.
  ["5,0", "", { VKeyCode: 37, KeyCmd: true, KeyCtrl: true }],
  ["5,1", "", { VKeyCode: 9, KeyCmd: true }],
  ["5,2", "", { VKeyCode: 39, KeyCmd: true, KeyCtrl: true }],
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
  for (const [at, kind, name] of LIVE) put(at, name, `com.rigdoctor.deck.${kind}`, {});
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
