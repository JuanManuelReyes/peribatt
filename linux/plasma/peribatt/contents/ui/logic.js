.pragma library
// Pure logic of the Plasma widget: no QML types, so linux/plasma/test runs it under Node.
//
// The widget only sees one-shot `peribatt-cli --json` runs, so it keeps, per device, what
// `peribatt_core::store::DeviceStore` keeps in the Windows app. These rules mirror store.rs
// and palette.rs (QML cannot call Rust); change them together:
// - a device its provider stops reporting counts as "no response", unless it was off;
// - "no response" shows the last battery reading, dimmed, for STALE_MS;
// - order: mouse, keyboard, headset, others; then by key;
// - colors and thresholds as in crates/windows/src/palette.rs.

var STALE_MS = 60 * 60 * 1000;

var KIND_RANK = { mouse: 0, keyboard: 1, headset: 2, other: 3 };

var LEVEL_COLORS = {
    charging: ["#1e78dc", "#ffffff"],
    low: ["#cd2828", "#ffffff"],
    warn: ["#f0af14", "#191919"],
    good: ["#289646", "#ffffff"],
};

/**
 * `{ providers: [name], devices: [{provider, key, name, kind, status}], errors: ["provider: message"] }`.
 * `providers` lists every provider in the output, also those that failed or found nothing.
 */
function parse(exitCode, stdout, stderr) {
    var out = { providers: [], devices: [], errors: [] };
    if (exitCode !== 0) {
        out.errors.push((stderr || "").trim() || "peribatt-cli exited with code " + exitCode);
        return out;
    }
    var providers;
    try {
        providers = JSON.parse(stdout);
    } catch (e) {
        out.errors.push("peribatt-cli: unreadable output");
        return out;
    }
    providers.forEach(function (p) {
        out.providers.push(p.provider);
        if (p.error) {
            out.errors.push(p.provider + ": " + p.error);
        }
        (p.devices || []).forEach(function (d) {
            out.devices.push({ provider: p.provider, key: d.key, name: d.name, kind: d.kind, status: d.status });
        });
    });
    return out;
}

function isBattery(status) {
    return status.state === "battery";
}

/**
 * Updates `memory` (key -> device) with one run and returns what to draw, in display order:
 * `[{key, name, kind, status, stale}]`. Only devices of providers in this run can go missing,
 * so a run where peribatt-cli itself failed changes nothing.
 */
function merge(memory, parsed, now) {
    var reported = {};
    parsed.devices.forEach(function (d) {
        reported[d.key] = true;
        var known = memory[d.key] || { lastGood: null, lastGoodAt: 0 };
        known.provider = d.provider;
        known.name = d.name;
        known.kind = d.kind;
        known.status = d.status;
        if (isBattery(d.status)) {
            known.lastGood = d.status;
            known.lastGoodAt = now;
        }
        memory[d.key] = known;
    });
    Object.keys(memory).forEach(function (key) {
        var known = memory[key];
        if (!reported[key] && parsed.providers.indexOf(known.provider) !== -1 && known.status.state !== "disconnected") {
            known.status = { state: "no_response" };
        }
    });
    return Object.keys(memory)
        .map(function (key) {
            return view(key, memory[key], now);
        })
        .sort(function (a, b) {
            return rank(a.kind) - rank(b.kind) || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0);
        });
}

function rank(kind) {
    return kind in KIND_RANK ? KIND_RANK[kind] : KIND_RANK.other;
}

function view(key, known, now) {
    var staleStatus = known.status.state === "no_response" && known.lastGood && now - known.lastGoodAt < STALE_MS;
    return {
        key: key,
        name: known.name,
        kind: known.kind,
        status: staleStatus ? known.lastGood : known.status,
        stale: Boolean(staleStatus),
    };
}

/** Same as `peribatt_i18n::short_age`. */
function shortAge(mins) {
    if (mins < 60) return mins + "m";
    if (mins < 2880) return Math.floor(mins / 60) + "h";
    return Math.floor(mins / 1440) + "d";
}

function level(percent, charging, low, warn) {
    if (charging) return "charging";
    if (percent <= low) return "low";
    if (percent <= warn) return "warn";
    return "good";
}

/**
 * How one device looks: `{fill, fillText, label, ratio, bolt, off}`. `fill` is null when no
 * fill is drawn; `off` means the outline takes the grey of the fill.
 */
function look(status, low, warn, light) {
    if (status.state === "battery") {
        var colors = LEVEL_COLORS[level(status.percent, status.charging, low, warn)];
        return {
            fill: colors[0],
            fillText: colors[1],
            label: String(status.percent),
            ratio: Math.min(status.percent, 100) / 100,
            bolt: status.charging,
            off: false,
        };
    }
    if (status.state === "present") {
        var age = status.since_charge_min;
        return {
            fill: null,
            fillText: "#ffffff",
            label: age !== null && age !== undefined && !status.cable ? shortAge(age) : "?",
            ratio: 0,
            bolt: status.cable,
            off: false,
        };
    }
    return { fill: light ? "#a5a5aa" : "#5f5f64", fillText: "#ebebeb", label: "–", ratio: 0, bolt: false, off: true };
}

function boltColor(light) {
    return light ? "#d79600" : "#ffcd00";
}

/** Grey a stale device's colors are pulled toward. */
function staleGrey(light) {
    return light ? "#c8c8c8" : "#464646";
}

/** Freedesktop icon names, drawn as masks in the panel's text color. */
function icon(kind) {
    switch (kind) {
        case "mouse":
            return "input-mouse-symbolic";
        case "keyboard":
            return "input-keyboard-symbolic";
        case "headset":
            return "audio-headset-symbolic";
        default:
            return "input-tablet-symbolic";
    }
}

/** One tooltip line per device, with the same labels the battery shows. */
function summary(device) {
    var s = device.status;
    var value = s.state === "battery" ? s.percent + "%" : s.state === "present" ? "?" : "–";
    if ((s.state === "battery" && s.charging) || (s.state === "present" && s.cable)) value += " ⚡";
    return device.name + "  " + value;
}

if (typeof module !== "undefined") {
    module.exports = { parse: parse, merge: merge, look: look, shortAge: shortAge, summary: summary, STALE_MS: STALE_MS };
}
