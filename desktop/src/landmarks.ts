/**
 * Public, city-level Riot sites for League NA, drawn as reference points: they come from public
 * information, not from a measurement on this PC. The game servers and the exchange where the relay
 * path enters Riot are both in Chicago, so they share one box. The hosts that answer ping for NA
 * sit in Ashburn, Los Angeles and Seattle, which is why ping probes mislead.
 */
export const LANDMARKS: { lat: number; lng: number; place: string; card: string; detail: string }[] = [
  { lat: 41.878, lng: -87.63, place: "Chicago, IL", card: "Riot · League NA servers", detail: "League of Legends NA game servers, and the Chicago exchange where a relay path enters Riot Direct" },
  { lat: 39.044, lng: -77.488, place: "Ashburn, VA", card: "Riot Direct · Ashburn", detail: "Riot Direct meets many ISPs here, then carries game traffic to Chicago on its own backbone. Riot hosts here answer ping; the game server does not" },
  { lat: 34.052, lng: -118.244, place: "Los Angeles, CA", card: "Riot Direct · Los Angeles", detail: "Riot Direct site whose hosts answer ping for NA, far from the Chicago game servers" },
  { lat: 47.606, lng: -122.332, place: "Seattle, WA", card: "Riot Direct · Seattle", detail: "Riot Direct site whose hosts answer ping for NA, far from the Chicago game servers" },
];
