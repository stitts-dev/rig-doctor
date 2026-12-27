import assert from "node:assert/strict";
import { test } from "node:test";
import { floorAt, floorName, heading } from "../../src/tarkov-map.ts";

const floor = (map, x, y, z) => floorName(map, floorAt(map, x, y, z));

test("a place's height picks its floor", () => {
  assert.equal(floor("Factory", 0, 0, 0), "Ground");
  assert.equal(floor("Factory", 0, 4, 0), "2nd floor");
  assert.equal(floor("Factory", 0, 9, 0), "3rd floor");
  assert.equal(floor("Factory", 0, -2, 0), "Tunnels");
  assert.equal(floor("Icebreaker", 0, 19, 0), "Infirmary");
  assert.equal(floor("Icebreaker", 0, 10, 0), "Engine room");
  assert.equal(floor("Icebreaker", 0, 14, 0), "Fuel pumps");
});

test("a floor that is only in some buildings needs the place to be in one", () => {
  assert.equal(floor("Customs", 200, 3, 150), "2nd floor", "in the dorms");
  assert.equal(floor("Customs", 200, 7, 150), "3rd floor", "in the dorms");
  assert.equal(floor("Customs", 0, 3, 150), "Ground", "on a hill");
  assert.equal(floor("Reserve", 0, -20, -100), "Ground", "outside every bunker");
  assert.equal(floor("Reserve", 50, -20, -100), "Bunkers");
});

test("a map with one floor, or none known, is on its first", () => {
  assert.equal(floorAt("Woods", 0, 50, 0), 0);
  assert.equal(floorAt("End of the Line", 0, 50, 0), 0);
});

test("a heading is turned with the picture", () => {
  // Most pictures are upside down against the game's axes: ahead along z is down.
  assert.equal(Math.round(Math.abs(heading("Woods", 0))), 180);
  assert.equal(Math.round(heading("Woods", 90)), -90);
  assert.equal(Math.round(heading("Factory", 0)), -90);
});
