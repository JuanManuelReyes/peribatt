// Unit tests for the Plasma widget's pure logic: node --test linux/plasma/test/logic.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// logic.js starts with QML's `.pragma library`, which is not JavaScript.
const source = readFileSync(new URL("../peribatt/contents/ui/logic.js", import.meta.url), "utf8").replace(/^\.pragma library\n/, "");
const module = { exports: {} };
new Function("module", source)(module);
const Logic = module.exports;

const HOUR = 60 * 60 * 1000;

function run(providers) {
    return JSON.stringify(providers.map(([provider, devices, error]) => ({ provider, devices, error: error ?? null })));
}

const mouse = (status) => ({ key: "bluetooth:068E:00AC", name: "BSK V3 PRO", kind: "mouse", status });
const headset = (status) => ({ key: "logitech_hidpp:0AFE", name: "Logitech G733", kind: "headset", status });
const battery = (percent, charging = false) => ({ state: "battery", percent, charging });

test("devices come in display order: mouse, keyboard, headset", () => {
    const parsed = Logic.parse(0, run([["logitech_hidpp", [headset(battery(64))]], ["bluetooth", [mouse(battery(62))]]]), "");
    const shown = Logic.merge({}, parsed, 0);
    assert.deepEqual(shown.map((d) => d.kind), ["mouse", "headset"]);
    assert.equal(shown[0].stale, false);
});

test("a device that vanishes keeps its last reading, dimmed, for an hour", () => {
    const memory = {};
    Logic.merge(memory, Logic.parse(0, run([["bluetooth", [mouse(battery(62))]]]), ""), 0);
    const soon = Logic.merge(memory, Logic.parse(0, run([["bluetooth", []]]), ""), HOUR - 1);
    assert.deepEqual(soon[0].status, battery(62));
    assert.equal(soon[0].stale, true);
    const later = Logic.merge(memory, Logic.parse(0, run([["bluetooth", []]]), ""), HOUR);
    assert.deepEqual(later[0].status, { state: "no_response" });
    assert.equal(later[0].stale, false);
});

test("a device that is off stays off when it vanishes", () => {
    const memory = {};
    Logic.merge(memory, Logic.parse(0, run([["logitech_hidpp", [headset({ state: "disconnected" })]]]), ""), 0);
    const shown = Logic.merge(memory, Logic.parse(0, run([["logitech_hidpp", []]]), ""), 1);
    assert.deepEqual(shown[0].status, { state: "disconnected" });
});

test("a failed peribatt-cli run changes nothing", () => {
    const memory = {};
    Logic.merge(memory, Logic.parse(0, run([["bluetooth", [mouse(battery(62))]]]), ""), 0);
    const parsed = Logic.parse(127, "", "sh: peribatt-cli: not found\n");
    assert.deepEqual(parsed.errors, ["sh: peribatt-cli: not found"]);
    const shown = Logic.merge(memory, parsed, 1);
    assert.deepEqual(shown[0].status, battery(62));
    assert.equal(shown[0].stale, false);
});

test("provider errors are listed", () => {
    const parsed = Logic.parse(0, run([["bluetooth", [], "BlueZ is not answering on D-Bus: x"]]), "");
    assert.deepEqual(parsed.errors, ["bluetooth: BlueZ is not answering on D-Bus: x"]);
    assert.equal(Logic.parse(0, "not json", "").errors.length, 1);
});

test("looks follow the Windows palette and thresholds", () => {
    assert.equal(Logic.look(battery(15), 15, 30, false).fill, "#cd2828");
    assert.equal(Logic.look(battery(16), 15, 30, false).fill, "#f0af14");
    assert.equal(Logic.look(battery(31), 15, 30, false).fill, "#289646");
    const charging = Logic.look(battery(52, true), 15, 30, false);
    assert.equal(charging.fill, "#1e78dc");
    assert.equal(charging.bolt, true);
    assert.equal(charging.label, "52");
    const off = Logic.look({ state: "no_response" }, 15, 30, true);
    assert.equal(off.label, "–");
    assert.equal(off.off, true);
    assert.equal(off.fill, "#a5a5aa");
    assert.equal(Logic.look({ state: "present", cable: false, since_charge_min: 2880 }, 15, 30, false).label, "2d");
    const cable = Logic.look({ state: "present", cable: true, since_charge_min: null }, 15, 30, false);
    assert.equal(cable.label, "?");
    assert.equal(cable.bolt, true);
});

test("short ages match peribatt_i18n::short_age", () => {
    assert.equal(Logic.shortAge(59), "59m");
    assert.equal(Logic.shortAge(60), "1h");
    assert.equal(Logic.shortAge(2879), "47h");
    assert.equal(Logic.shortAge(2880), "2d");
});

test("tooltip lines use the battery labels", () => {
    assert.equal(Logic.summary({ name: "Logitech G733", status: battery(52, true) }), "Logitech G733  52% ⚡");
    assert.equal(Logic.summary({ name: "BSK V3 PRO", status: { state: "disconnected" } }), "BSK V3 PRO  –");
});
