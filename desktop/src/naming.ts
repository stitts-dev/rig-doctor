// The naming box: types a name for one device at home. Enter saves, Escape closes. The backend knows
// which device it is for (src-tauri/src/home.rs) and closes the window once the name is saved.
import { createBackend } from "./backend";
import { NAME_MAX, type Kind } from "./home-view";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const api = await createBackend();
const form = $<HTMLFormElement>("naming");
const input = $<HTMLInputElement>("name");
let id = 0;

async function fill(): Promise<void> {
  const d = await api.call<{ id: number; name: string; kind: Kind | null; ends: number | null } | null>("home_naming");
  if (!d) return close();
  id = d.id;
  input.value = [...d.name].slice(0, NAME_MAX).join("");
  $("which").textContent = d.ends == null ? "Device name" : `Name the device ending in .${d.ends}`;
  form.querySelector<HTMLInputElement>(`[value="${d.kind ?? "other"}"]`)!.checked = true;
  $("said").textContent = "";
  input.focus();
  input.select();
}

function close(): void {
  void api.call("home_naming_close");
}

form.addEventListener("submit", (e) => {
  e.preventDefault();
  const kind = new FormData(form).get("kind");
  api.call("home_name", { id, name: input.value, kind }).catch((err) => ($("said").textContent = String(err)));
});
$("cancel").addEventListener("click", close);
document.addEventListener("keydown", (e) => e.key === "Escape" && close());
// Asked for another device while already open.
api.on("naming-for", () => void fill());
void api.call("home_naming_fit", { dpr: window.devicePixelRatio }).catch(() => {});
void fill();
