// Isolated DOM only (jsdom 26). Run with --bench for timings without input or hardware.
const { JSDOM } = require("jsdom");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const source = fs.readFileSync("ui/monitor.js", "utf8");

function fixture(history, settings = {}) {
  const { window } = new JSDOM("<main></main>", { runScripts: "outside-only", pretendToBeVisual: true });
  window.eval(source);
  const notices = [];
  let reads = 0;
  const api = {
    sample: () => history.at(-1),
    history: () => { reads++; return history; },
    getSettings: () => settings,
    razer: () => ({ battery: 68 }),
    icon: () => "",
    toast: (message) => notices.push(message),
  };
  const $ = (selector) => window.document.querySelector(selector);
  window.drawMonitor($("main"), api);
  return {
    $, window, api, notices, reads: () => reads,
    tick(sample, visible = true) {
      history.push(sample);
      if (history.length > 1200) history.shift();
      window.monitorTick(sample, api, visible);
    },
  };
}

function benchmark(interval) {
  const keys = [
    "gpu_temp", "cpu_temp", "liquid_temp", "pump_rpm", "fan_rpm", "cha1_rpm", "cha2_rpm",
    "cha3_rpm", "cpu_rpm", "cpu_opt_rpm", "aio_rpm", "gpu_fan", "cpu_load", "gpu_load", "ram_load",
    "ram_used", "gpu_power", "cpu_clock", "gpu_clock", "gpu_memory_clock", "gpu_memory_load",
  ];
  const make = (i) => {
    const row = { timestamp: 1800000000000 + i * interval };
    keys.forEach((key, j) => { row[key] = (i * 13 + 19 * j) % 500 / 10 + 20; });
    return row;
  };
  const data = Array.from({ length: 1200 }, (_, i) => make(i));
  const f = fixture(data);
  const times = [];
  for (let i = 1200; i < 1320; i++) {
    const row = make(i);
    const start = performance.now();
    f.tick(row);
    if (i >= 1220) times.push(performance.now() - start);
  }
  times.sort((a, b) => a - b);
  const percentile = (p) => +times[Math.ceil(times.length * p / 100) - 1].toFixed(2);
  const paths = keys.map((k) => f.$("#rcm-" + k + " .trend path"));
  for (const [j, key] of keys.entries()) {
    const rows = data.filter((s) => s.timestamp >= data.at(-1).timestamp - 300000);
    const low = Math.min(...rows.map((r) => r[key]));
    const high = Math.max(...rows.map((r) => r[key]));
    const d = rows.map((r, i) => {
      const x = (r.timestamp - rows[0].timestamp) * 140 / (rows.at(-1).timestamp - rows[0].timestamp);
      const y = 25 - 22 * (r[key] - low) / (high - low);
      return (i ? "L" : "M") + x.toFixed(2) + " " + y.toFixed(2) + (i ? "" : "l0 0");
    }).join("");
    assert.equal(paths[j].getAttribute("d"), d);
  }
  console.log({ interval, samples: times.length, p50: percentile(50), p95: percentile(95), p99: percentile(99),
    historyReads: f.reads(), paths: paths.length });
  f.window.close();
}

if (process.argv.includes("--bench")) {
  for (const interval of [3000, 250]) benchmark(interval);
} else {
  const test = require("node:test");
  test("automatic CPU reading opens first and respects the selected chart", () => {
    const now = Date.now();
    const { $, window, api, tick } = fixture([]);
    try {
      tick({ timestamp: now, cpu_temp: 50, gpu_temp: 35, board_automatic: true });
      assert.equal($("#rcm-metric").value, "cpu_temp");
      assert.equal($("#rcm-current").textContent, "50 °C");
      assert.equal($("#rcm-auto").hidden, true);
      window.drawMonitor($("main"), api, "gpu_temp");
      tick({ timestamp: now + 3000, cpu_temp: 49, gpu_temp: 36, board_automatic: true });
      assert.equal($("#rcm-current").textContent, "36 °C");
    } finally { window.close(); }
  });
  function boardFixture(extra = {}) {
    const now = Date.now();
    const blocked = { timestamp: now - 3000, cpu_temp: null, board_access_required: true,
      reasons: { cpu_temp: "Windows refuse l’accès à asComSvc (0x80070005)." }, ...extra };
    const history = [blocked];
    const f = fixture(history);
    const approvals = [], calls = [];
    f.api.dialog = (_title, _body, _ok, approve) => approvals.push(approve);
    f.api.call = async (action, args) => {
      calls.push([action, { ...args }]);
      if (action === "sensors_setup.install") return { ok: true, installed: true, message: "Installé" };
      return { connected: true, elevated: true, active: [], sample: { cpu_temp: 56 } };
    };
    f.window.drawMonitor(f.$("main"), f.api, "cpu_temp");
    return { ...f, blocked, now, history, approvals, calls };
  }
  test("a failed service reading in preview offers no inaccessible session action", () => {
    const { $, window, api, blocked, calls, tick, now } = boardFixture();
    try {
      api.sensorPreview = () => true;
      tick({ ...blocked, timestamp: now, board_auto_error: "Indisponible" });
      assert.equal($("#rcm-access").hidden, true);
      assert.equal($("#rcm-auto").hidden, true);
      assert.match($(".empty p").textContent, /LED et refroidissement/);
      assert.deepEqual(calls, []);
    } finally { window.close(); }
  });
  test("automatic sensing is opt-in and waits for telemetry after installation", async () => {
    const { $, window, api, calls, approvals, history, notices, tick, now } = boardFixture({ board_auto_available: true });
    try {
      const auto = $("#rcm-auto"), once = $("#rcm-access");
      assert.equal(auto.hidden, false);
      assert(auto.classList.contains("primary"));
      assert.equal(once.hidden, false);
      assert(!once.classList.contains("primary"));
      assert.equal(once.textContent.trim(), "Pour cette session");
      assert.equal(approvals.length, 0);
      api.dialog = (_title, body, ok, approve) => {
        assert.match(body, /RustCore Chroma - Lecture des sondes CPU/);
        assert.match(body, /20 secondes/);
        assert.match(body, /Applications installées/);
        assert.equal(ok, "Installer");
        approvals.push(approve);
      };
      auto.onclick();
      assert.deepEqual(calls, []);
      const confirm = approvals.shift();
      await Promise.all([confirm(), confirm()]);
      assert.deepEqual(calls, [["sensors_setup.install", { confirm: true }]]);
      assert.equal(auto.hidden, true);
      assert.equal(once.hidden, true);
      assert.equal(history.length, 1);
      assert.equal($("#rcm-current").textContent, "—");
      assert.match(notices[0], /prochain relevé/);
      tick({ timestamp: now, cpu_temp: 50.5 });
      assert.equal($("#rcm-current").textContent, "50,5 °C");
      assert.equal(auto.hidden, true);
      assert.equal(calls.length, 1);
    } finally { window.close(); }
  });
  test("cancelled setup keeps both options and a retry does not start cooling control", async () => {
    const { $, window, api, calls, approvals } = boardFixture({ board_auto_available: true });
    try {
      const auto = $("#rcm-auto"), installed = api.call;
      auto.onclick();
      approvals.pop(); // The user closed the confirmation.
      assert.deepEqual(calls, []);
      for (const result of [{ ok: false, installed: false, message: "Installation annulée." }, { ok: true, installed: false }]) {
        api.call = async () => result;
        auto.onclick();
        await assert.rejects(approvals.pop()(), /annulée|non confirmée/);
        assert.equal(auto.hidden, false);
        assert.equal($("#rcm-access").hidden, false);
      }
      api.call = installed;
      auto.onclick();
      await approvals.pop()();
      assert.deepEqual(calls, [["sensors_setup.install", { confirm: true }]]);
    } finally { window.close(); }
  });
  test("eligibility is rechecked on confirmation and temporary access never installs the service", async () => {
    const { $, window, calls, approvals, tick, blocked, now } = boardFixture({ board_auto_available: true });
    try {
      const auto = $("#rcm-auto"), once = $("#rcm-access");
      auto.onclick();
      tick({ ...blocked, timestamp: now, board_auto_available: false });
      await approvals.pop()();
      assert.deepEqual(calls, []);
      assert.equal(auto.hidden, true);
      assert.equal(once.textContent.trim(), "Autoriser la lecture");
      tick({ ...blocked, timestamp: now + 3000 });
      once.onclick();
      await approvals.pop()();
      assert.deepEqual(calls, [["cooling.connect", { confirm: true }]]);
    } finally { window.close(); }
  });
  test("blocked CPU needs explicit confirmation and only a telemetry tick updates the plot", async () => {
    const { $, window, calls, approvals, history, tick, now } = boardFixture();
    try {
      const access = $("#rcm-access");
      assert.equal(access.hidden, false);
      assert.equal($("#rcm-auto").hidden, true);
      assert.match($("#rcm-chart .empty").textContent, /autorisation/i);
      assert.equal(approvals.length, 0);
      access.onclick();
      assert.equal(approvals.length, 1);
      assert.deepEqual(calls, []);
      await approvals[0]();
      assert.deepEqual(calls, [["cooling.connect", { confirm: true }]]);
      assert.equal(access.hidden, true);
      assert.equal(history.length, 1);
      assert.equal($("#rcm-current").textContent, "—");
      assert.equal($(".trace").getAttribute("d"), "");
      tick({ timestamp: now, cpu_temp: 47.5, board_provider: "acpi", cpu_sensor: "TSI0" });
      assert.equal($("#rcm-current").textContent, "47,5 °C");
      assert.equal($("#rcm-chart .empty").hidden, true);
      assert.match($(".trace").getAttribute("d"), /^M1000\.00 /);
      assert.equal(access.hidden, true);
    } finally { window.close(); }
  });
  test("cancelled or unelevated access can be retried without losing earlier CPU readings", async () => {
    const { $, window, api, calls, approvals, blocked, tick, now } = boardFixture();
    try {
      const access = $("#rcm-access"), connect = api.call;
      tick({ timestamp: now, cpu_temp: 42 });
      tick({ ...blocked, timestamp: now + 3000 });
      assert.equal($("#rcm-chart .empty").hidden, true);
      assert.equal(access.hidden, false);
      api.call = async () => { throw Error("Autorisation Windows annulée."); };
      access.onclick();
      await assert.rejects(approvals.shift()(), /annulée/);
      assert.equal(access.hidden, false);
      api.call = async () => ({ connected: true, elevated: false });
      access.onclick();
      await assert.rejects(approvals.shift()(), /indisponible/);
      assert.equal(access.hidden, false);
      api.call = connect;
      access.onclick();
      await approvals.shift()();
      assert.deepEqual(calls, [["cooling.connect", { confirm: true }]]);
      assert.equal($("#rcm-current").textContent, "—");
      tick({ timestamp: now + 6000, cpu_temp: 48 });
      assert.equal($("#rcm-bounds").textContent, "Min. 42 °C   ·   Max. 48 °C");
      assert.match($(".trace").getAttribute("d"), /^M[^L]+M1000\.00 /);
    } finally { window.close(); }
  });
  test("GPU, active channels and existing elevation cannot initiate a new board session", async () => {
    const { $, window, api, calls, approvals, blocked, tick, now } = boardFixture();
    try {
      window.drawMonitor($("main"), api, "gpu_temp");
      assert.equal($("#rcm-access").hidden, true);
      $("#rcm-access").onclick();
      assert.equal(approvals.length, 0);
      window.drawMonitor($("main"), api, "cpu_temp");
      const access = $("#rcm-access");
      access.onclick();
      // Another control took ownership while the confirmation was pending.
      tick({ ...blocked, timestamp: now, cooling_control: { connected: true, active: [{ channel: "gpu" }] } });
      assert.equal(access.hidden, true);
      await approvals.shift()();
      tick({ ...blocked, timestamp: now + 3000, cooling_control: { connected: true, elevated: true, active: [] } });
      assert.equal(access.hidden, true);
      access.onclick();
      tick({ ...blocked, timestamp: now + 6000, board_access_required: false });
      assert.equal(access.hidden, true);
      assert.equal(approvals.length, 0);
      assert.deepEqual(calls, []);
    } finally { window.close(); }
  });
  test("a PC without GPU telemetry starts on an available sensor and preserves explicit choices", () => {
    const now = Date.now();
    const { $, window, api, tick } = fixture([]);
    try {
      tick({ timestamp: now - 3000, cpu_temp: 54 });
      assert.equal($("#rcm-metric").value, "cpu_temp");
      assert.equal($("#rcm-current").textContent, "54 °C");
      assert.equal($("#rcm-chart .empty").hidden, true);
      tick({ timestamp: now, cpu_temp: 55, gpu_temp: 38 });
      assert.equal($("#rcm-metric").value, "cpu_temp");
      window.drawMonitor($("main"), api, "liquid_temp");
      assert.equal($("#rcm-metric").value, "liquid_temp");
      assert.equal($("#rcm-chart .empty").hidden, false);
      assert.equal($("#rcm-current").textContent, "—");
    } finally { window.close(); }
  });
  test("120 acquisitions preserve chart, axes and unchanged status instead of repeating announcements", () => {
    const now = Date.now();
    const { $, window, tick } = fixture([{ timestamp: now, cpu_temp: 54 }]);
    try {
      const selectors = ["#rcm-chart svg", ".trace", ".stamp", ".tick", "#rcm-note span"];
      const nodes = selectors.map($);
      assert(nodes.every(Boolean));
      for (let i = 1; i <= 120; i++) {
        tick({ timestamp: now + i * 1000, cpu_temp: 54 + i % 4 });
        selectors.forEach((s, j) => assert.equal($(s), nodes[j]));
      }
      assert.match($(".trace").getAttribute("d"), /^M.+L1000\.00 /);
      assert.equal($(".end-dot").hidden, false);
    } finally { window.close(); }
  });
  test("one sample delivered twice does not trigger a threshold alert", () => {
    const now = Date.now();
    const { $, window, tick, notices } = fixture([], { monitorAlerts: { cpu_temp: { value: 80, direction: "high" } } });
    try {
      tick({ timestamp: now - 3000, cpu_temp: 85 });
      tick({ timestamp: now - 3000, cpu_temp: 85 });
      assert.equal(notices.length, 0);
      tick({ timestamp: now, cpu_temp: 84 });
      assert.equal(notices.length, 1);
      assert.match($("#rcm-cpu_temp [data-alarm]").getAttribute("aria-label"), /≥ 80 °C · en cours/);
      assert.match($(".threshold").getAttribute("d"), /^M0 .+H1000$/);
    } finally { window.close(); }
  });
  test("clock corrections and invalid timestamps cannot break the plot or project data into the future", () => {
    const now = Date.now();
    const { $, window, tick } = fixture([{ timestamp: now, cpu_temp: 50 }]);
    try {
      tick({ timestamp: now - 3600000, cpu_temp: 43 });
      assert.equal($("#rcm-bounds").textContent, "Min. 43 °C   ·   Max. 43 °C");
      assert.match($(".trace").getAttribute("d"), /^M1000\.00 [0-9.]+l0 0$/);
      tick({ timestamp: 9e15, cpu_temp: 70 });
      assert.equal($("#rcm-when").textContent, "En attente");
      assert.equal($("#rcm-cpu_temp [data-max]").textContent, "50");
    } finally { window.close(); }
  });
  test("trends preserve gaps, isolated points, exact coordinates and constant values", () => {
    const now = Date.now();
    const history = [
      { timestamp: now - 400000, gpu_temp: 98 },
      { timestamp: now - 20000, gpu_temp: 30, cpu_temp: 44 },
      { timestamp: now - 19000, gpu_temp: 32, cpu_temp: 44 },
      { timestamp: now - 18000 },
      { timestamp: now - 17000, gpu_temp: 33 },
      { timestamp: now, gpu_temp: 34 },
    ];
    const { $, window, tick, reads } = fixture(history);
    try {
      assert.equal($("#rcm-gpu_temp .trend path").getAttribute("d"),
        "M0.00 25.00l0 0L7.00 14.00M21.00 8.50l0 0M140.00 3.00l0 0");
      assert.equal($("#rcm-cpu_temp .trend path").getAttribute("d"), "M0.00 14.00l0 0L7.00 14.00");
      assert.equal($("#rcm-aio_rpm .trend path").getAttribute("d"), "");
      assert.equal($("#rcm-gpu_temp [data-max]").textContent, "98");
      const before = reads(), segment = $("#rcm-segments i");
      tick({ timestamp: now + 3000, gpu_temp: 35 });
      assert.equal(reads() - before, 1);
      assert.equal($("#rcm-segments i"), segment);
    } finally { window.close(); }
  });
  test("hidden monitor records extrema and alerts without drawing, then refreshes once", () => {
    const f = fixture([], { monitorAlerts: { gpu_temp: { value: 80, direction: "high" } } });
    const { $, tick, reads, window, api, notices } = f;
    try {
      const now = Date.now(), before = reads();
      assert($("#rcm-chart .empty"));
      tick({ timestamp: now - 3000, gpu_temp: 90 }, false);
      tick({ timestamp: now, gpu_temp: 81 }, false);
      assert.equal(notices.length, 1);
      assert.equal(reads(), before);
      assert($("#rcm-chart .empty"));
      window.refreshMonitor(api);
      assert.equal(reads(), before + 1);
      assert.equal($("#rcm-current").textContent, "81 °C");
      assert.equal($("#rcm-gpu_temp [data-max]").textContent, "90");
      assert($("#rcm-gpu_temp [data-now]").classList.contains("warn"));
      $("main").replaceChildren();
      tick({ timestamp: now + 1, gpu_temp: 40 });
      window.refreshMonitor(api);
      assert.equal(reads(), before + 1);
      window.drawMonitor($("main"), api);
      assert.equal($("#rcm-current").textContent, "40 °C");
      assert(!$("#rcm-gpu_temp [data-now]").classList.contains("warn"));
    } finally { window.close(); }
  });
}
