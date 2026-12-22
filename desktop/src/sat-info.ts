// What a satellite is, in plain words, for the wallpaper's satellite card: its kind, whose it is,
// where it went up from, and a sentence on what it is for. The catalogue (wallpaper_satcat) gives
// the first three as codes; the sentence comes from the lists here, by the satellite's name. A
// satellite no list knows gets a sentence about its kind only. Nothing is guessed.

/** What the public catalogue says about one satellite. See SatFact in src-tauri/src/wallpaper.rs. */
export interface SatFact { id: number; kind: string; owner: string; launched: string; site: string; status: string }

/** Which model a satellite is drawn as. */
export type Shape = "station" | "satellite" | "stage" | "debris";

export interface SatInfo {
  shape: Shape;
  /** "Space station", "Satellite", "Rocket stage" or "Debris". */
  kind: string;
  /** A sentence or two on what it is. */
  what: string;
  /** Whose it is, in words. Empty when the catalogue has no record. */
  owner: string;
  /** Where it went up from, in words. Empty when not known. */
  site: string;
  /** "Working", "No longer working", or empty when not known. */
  status: string;
}

/** The catalogue's owner codes, for the ones that fly in low orbit. An unlisted code is shown as it is. */
const OWNERS: Record<string, string> = {
  US: "United States", CIS: "Russia (or the Soviet Union)", PRC: "China", JPN: "Japan", IND: "India", ESA: "European Space Agency",
  FR: "France", GER: "Germany", IT: "Italy", UK: "United Kingdom", CA: "Canada", ISS: "International (space station partners)",
  ISRA: "Israel", SKOR: "South Korea", BRAZ: "Brazil", ARGN: "Argentina", SPN: "Spain", AUS: "Australia", UKR: "Ukraine",
  TURK: "Turkey", UAE: "United Arab Emirates", ROC: "Taiwan", THAI: "Thailand", INDO: "Indonesia", SWED: "Sweden",
  NETH: "Netherlands", LUXE: "Luxembourg", EUME: "Europe (weather agency)", ORB: "Orbcomm", IRID: "Iridium", GLOB: "Globalstar",
};

/** The catalogue's launch site codes. An unlisted code is shown as it is. */
const SITES: Record<string, string> = {
  AFETR: "Cape Canaveral, Florida", AFWTR: "Vandenberg, California", KSC: "Kennedy Space Center, Florida", WLPIS: "Wallops Island, Virginia",
  TTMTR: "Baikonur, Kazakhstan", PLMSC: "Plesetsk, Russia", VOSTO: "Vostochny, Russia", KYMSC: "Kapustin Yar, Russia", DLS: "Dombarovsky, Russia", SVOBO: "Svobodny, Russia",
  JSC: "Jiuquan, China", TAISC: "Taiyuan, China", XICLF: "Xichang, China", WSC: "Wenchang, China", YSLA: "the Yellow Sea",
  FRGUI: "Kourou, French Guiana", SRILR: "Sriharikota, India", TANSC: "Tanegashima, Japan", KSCUT: "Uchinoura, Japan",
  RLLB: "Mahia, New Zealand", KODAK: "Kodiak, Alaska", NSC: "Naro, South Korea", SEAL: "a platform at sea", WRAS: "an aircraft over the ocean",
};

/** Rockets, by how the catalogue starts a spent stage's name. */
const ROCKETS: [RegExp, string][] = [
  [/^SL-3\b/, "a Soviet Vostok rocket"], [/^SL-6\b/, "a Soviet Molniya rocket"], [/^SL-8\b/, "a Soviet Kosmos-3M rocket"],
  [/^SL-12\b/, "a Soviet Proton rocket"], [/^SL-14\b/, "a Soviet Tsyklon-3 rocket"], [/^SL-16\b/, "a Soviet Zenit rocket"],
  [/^SL-4\b/, "a Soyuz rocket"], [/^SL-/, "a Soviet or Russian rocket"], [/^CZ-/, "a Chinese Long March rocket"],
  [/^ARIANE/, "a European Ariane rocket"], [/^H-2A|^H-2B|^H-II/, "a Japanese H-II rocket"], [/^ATLAS/, "an American Atlas rocket"],
  [/^DELTA/, "an American Delta rocket"], [/^FALCON/, "a SpaceX Falcon rocket"], [/^TITAN/, "an American Titan rocket"],
  [/^THOR/, "an American Thor rocket"], [/^PSLV|^GSLV/, "an Indian rocket"], [/^BREEZE|^FREGAT/, "a Russian upper stage"],
  [/^ELECTRON/, "a Rocket Lab Electron rocket"], [/^PEGASUS/, "an air-launched Pegasus rocket"], [/^VEGA/, "a European Vega rocket"],
];

/** What well-known satellites and families are for, by the start of the name. First match wins. */
const FAMILIES: [RegExp, string][] = [
  [/^ISS\b/, "The International Space Station: a crewed laboratory about the size of a football field. People have lived on it without a break since 2000."],
  [/^CSS\b|^TIANHE|^WENTIAN|^MENGTIAN/, "China's space station, Tiangong. Crews of three live and work on it in six-month shifts."],
  [/^HST\b|^HUBBLE/, "The Hubble Space Telescope. It has photographed the universe from above the air since 1990."],
  [/^SOYUZ/, "A Russian Soyuz crew capsule, the ship that carries people to and from the space station."],
  [/^PROGRESS/, "A Russian Progress cargo ship, carrying supplies to the space station."],
  [/^CREW DRAGON|^DRAGON/, "A SpaceX Dragon capsule, carrying crew or cargo to the space station."],
  [/^CYGNUS/, "A Cygnus cargo ship, carrying supplies to the space station."],
  [/^SHENZHOU/, "A Chinese Shenzhou crew capsule, the ship that carries people to China's space station."],
  [/^TIANZHOU/, "A Chinese Tianzhou cargo ship, carrying supplies to China's space station."],
  [/^STARLINK/, "One of SpaceX's Starlink satellites. Thousands of them beam internet to dishes on the ground."],
  [/^ONEWEB/, "One of the OneWeb satellites, a fleet that beams internet to the ground."],
  [/^IRIDIUM/, "An Iridium satellite, part of a fleet that connects satellite phones anywhere on Earth."],
  [/^GLOBALSTAR/, "A Globalstar satellite, part of a fleet for satellite phones and trackers."],
  [/^ORBCOMM/, "An Orbcomm satellite, relaying short messages from trucks, ships and machines."],
  [/^BLUEWALKER|^BLUEBIRD/, "A test satellite with a very large antenna, built to connect ordinary mobile phones from space. It is one of the brightest things in the night sky."],
  [/^COSMO-SKYMED/, "An Italian radar satellite. It maps the ground day or night and through cloud, for both civil and military use."],
  [/^COSMOS/, "A Soviet or Russian government satellite. 'Cosmos' is the catch-all name for their military and science missions; many are long dead and still circling."],
  [/^INTERCOSMOS/, "A science satellite from a Soviet-led programme shared with allied countries."],
  [/^METEOR/, "A Russian weather satellite."],
  [/^RESURS|^OKEAN/, "A Soviet or Russian satellite for watching the land and the oceans."],
  [/^NOAA|^SUOMI|^JPSS|^DMSP|^TIROS|^NIMBUS/, "An American weather satellite, photographing clouds and measuring the air as it passes over."],
  [/^FENGYUN|^FY-/, "A Chinese weather satellite."],
  [/^METOP/, "A European weather satellite."],
  [/^LANDSAT/, "A Landsat satellite. The series has photographed all of Earth's land, over and over, since 1972."],
  [/^SENTINEL/, "A European Sentinel satellite, watching Earth's land, sea and air for the Copernicus programme."],
  [/^ENVISAT/, "Envisat, a bus-sized European satellite that studied Earth's environment. It went silent in 2012 and is now one of the largest dead objects in orbit."],
  [/^ERS-/, "A European radar satellite that mapped the ground, ice and oceans. No longer working."],
  [/^TERRA\b|^AQUA\b|^AURA\b/, "A NASA satellite studying Earth's land, water and air."],
  [/^SEASAT/, "Seasat, a 1978 NASA satellite that was the first to map the oceans by radar. It failed after 105 days and still circles."],
  [/^ALOS|^ADEOS|^MIDORI|^DAICHI/, "A Japanese satellite for watching the Earth."],
  [/^AJISAI|^LAGEOS|^STARLETTE|^STELLA|^LARES/, "A mirror ball. It has no power and does nothing but reflect laser beams fired from the ground, to measure the Earth's shape precisely."],
  [/^SPOT\b|^SPOT /, "A French satellite that photographs the ground."],
  [/^PLEIADES|^WORLDVIEW|^GEOEYE|^IKONOS|^QUICKBIRD/, "A satellite that takes sharp photographs of the ground, the kind used in online maps."],
  [/^RADARSAT/, "A Canadian radar satellite, mapping ice, sea and land through cloud."],
  [/^SAOCOM/, "An Argentine radar satellite that measures soil moisture and helps in disasters."],
  [/^YAOGAN/, "A Chinese Yaogan satellite. Officially for watching the land; widely understood to be military."],
  [/^ZIYUAN|^GAOFEN|^CBERS|^HAIYANG/, "A Chinese satellite for watching the land or the sea."],
  [/^TIANGONG/, "A Chinese space laboratory."],
  [/^USA \d|^NROL|^LACROSSE|^KH-/, "A classified United States military or intelligence satellite. What it does is not public."],
  [/^OAO|^ASTRO|^SUZAKU|^AKARI|^HITOMI|^SWIFT|^FERMI|^NUSTAR|^IXPE|^XRISM/, "A space telescope, studying the sky in light the air blocks from the ground."],
  [/^GENESIS/, "An inflatable test module, launched to try out blow-up space station rooms."],
  [/^ICESAT|^CRYOSAT|^GRACE|^SWARM|^GOCE|^CALIPSO|^CLOUDSAT|^JASON|^TOPEX|^SMAP|^GPM/, "A science satellite measuring the Earth: its ice, seas, air or gravity."],
  [/^ISIS|^ALOUETTE/, "An early Canadian science satellite that studied the upper air."],
  [/^HELIOS/, "A French military satellite that photographs the ground."],
  [/^ACS3/, "A NASA test of a solar sail: a thin reflective sheet pushed along by sunlight."],
  [/^POISK|^ZARYA|^ZVEZDA|^NAUKA|^UNITY/, "A module of the International Space Station."],
];

const KINDS: Record<Shape, { kind: string; what: string }> = {
  station: { kind: "Space station", what: "A crewed space station." },
  satellite: { kind: "Satellite", what: "A satellite. There is no plain description of this one on file." },
  stage: { kind: "Rocket stage", what: "A spent rocket stage: the top part of a rocket, left in orbit after it let its satellite go. It does nothing now." },
  debris: { kind: "Debris", what: "A piece of a satellite or rocket that broke up. It does nothing and can't be steered." },
};

/** What is known about a satellite, from its catalogue name and, when there is one, its catalogue record. */
export function satInfo(name: string, fact?: SatFact): SatInfo {
  const n = name.toUpperCase();
  const shape: Shape =
    /^ISS\b|^CSS\b/.test(n) ? "station" : fact?.kind === "R/B" || /\bR\/B\b/.test(n) ? "stage" : fact?.kind === "DEB" || /\bDEB\b/.test(n) ? "debris" : "satellite";
  let what = KINDS[shape].what;
  if (shape === "stage") {
    const rocket = ROCKETS.find(([re]) => re.test(n))?.[1];
    if (rocket) what = `A spent stage of ${rocket}: the top part, left in orbit after it let its satellite go. It does nothing now.`;
  } else if (shape !== "debris") {
    what = FAMILIES.find(([re]) => re.test(n))?.[1] ?? what;
  }
  const status = shape === "stage" || shape === "debris" ? "" : fact?.status === "+" || fact?.status === "P" || fact?.status === "B" ? "Working" : fact?.status === "-" || fact?.status === "D" ? "No longer working" : "";
  return {
    shape,
    kind: KINDS[shape].kind,
    what,
    owner: fact?.owner ? (OWNERS[fact.owner] ?? fact.owner) : "",
    site: fact?.site ? (SITES[fact.site] ?? fact.site) : "",
    status,
  };
}
