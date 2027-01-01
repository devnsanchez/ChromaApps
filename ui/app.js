"use strict";
const $ = (s) => document.querySelector(s),
  $$ = (s) => [...document.querySelectorAll(s)],
  clone = (v) => structuredClone(v),
  esc = (s) =>
    String(s ?? "").replace(
      /[<>"'&]/g,
      (k) => ({ "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;", "&": "&amp;" })[k],
    );
const ic = (k, n = 18) =>
  `<svg class="icon" aria-hidden="true" style="width:${n}px;height:${n}px" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${paths[k] || paths.CircleHelp}</svg>`;
const button = (id, k, label, cls = "") =>
  `<button type="button" class="${cls}" data-act="${id}" title="${esc(label)}" aria-label="${esc(label)}">${k ? ic(k) : ""}${!cls.includes("sq") ? `<span>${esc(label)}</span>` : ""}</button>`;
const main = $("#main"),
  dlg = $("#dialog"),
  rpc = new Map();
let serial = 0,
  toastTimer;
function notify(msg) {
  $("#toast").textContent = String(msg);
  $("#toast").className = "shown";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => ($("#toast").className = ""), 4000);
}
function call(action, args = {}) {
  return new Promise((resolve, reject) => {
    const n = ++serial;
    rpc.set(n, { resolve, reject });
    window.ipc.postMessage(JSON.stringify({ ...args, action, n }));
  });
}
window.receive = (n, error, data) => {
  const job = rpc.get(n);
  if (job) {
    rpc.delete(n);
    error ? job.reject(new Error(error)) : job.resolve(data);
  }
};
function command(action, payload = {}) {
  window.ipc.postMessage(JSON.stringify({ ...payload, n: ++serial, action }));
}
window.busyQuit = () => notify("Attends la fin de la commande matérielle avant de quitter.");
const choices = (o, key) =>
  Object.entries(o)
    .map(([v, n]) => `<option value="${esc(v)}" ${String(key) === v ? "selected" : ""}>${esc(n)}</option>`)
    .join("");
const check = (id, title, val = false) =>
  `<label class="checkline"><input id="${id}" type="checkbox" ${val ? "checked" : ""}>${esc(title)}</label>`;
const palette = [
  "#FF4452",
  "#FF902B",
  "#FFDC50",
  "#32DF8C",
  "#20D1FE",
  "#3465FF",
  "#A900FF",
  "#FB57B9",
  "#FFFFFF",
];
const hsv = (h, s, v) => {
  h = ((h % 360) + 360) % 360;
  return [5, 3, 1].map((n) => {
    const k = (n + h / 60) % 6;
    return Math.round(255 * v * (1 - s * Math.max(0, Math.min(k, 4 - k, 1))));
  });
};
const rgb = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16)),
  clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const hex = (arr) =>
  "#" +
  arr
    .map((v) => clamp(Math.round(v), 0, 255).toString(16).padStart(2, "0"))
    .join("")
    .toUpperCase();
const valid = (c) => typeof c === "string" && /^#[a-fA-F0-9]{6}$/.test(c);
function toHSV(c) {
  const [r, g, b] = rgb(c).map((n) => n / 255),
    v = Math.max(r, g, b),
    d = v - Math.min(r, g, b);
  return [
    d ? ((v === r ? (g - b) / d : v === g ? (b - r) / d + 2 : (r - g) / d + 4) * 60 + 360) % 360 : 0,
    v ? d / v : 0,
    v,
  ];
}
function mix(a, b, x) {
  const y = rgb(b);
  return hex(rgb(a).map((v, i) => v * (1 - x) + y[i] * x));
}
const pages = {
  home: ["LayoutDashboard", "Mon installation"],
  studio: ["Palette", "Éclairage"],
  cooling: ["Fan", "Refroidissement"],
  display: ["Monitor", "Écran"],
  profiles: ["Layers", "Profils"],
  monitor: ["Activity", "Suivi"],
  diagnostic: ["ScanLine", "Diagnostic"],
  migration: ["Import", "Migration"],
  settings: ["Settings", "Paramètres"],
};
const names = {
  monitor: "Dos écran",
  board: "Tour · ASUS",
  logo: "Logo Kraken",
  ring: "Anneau",
  keyboard: "Clavier",
  mouse: "Souris",
  dock: "Dock",
};
const icons = {
  monitor: "Monitor",
  board: "Cpu",
  ring: "CircleDot",
  logo: "Droplets",
  keyboard: "Keyboard",
  mouse: "Mouse",
  dock: "Dock",
};
const modes = {
  fixed: "Fixe",
  breath: "Respiration",
  wave: "Onde",
  rainbow: "Arc-en-ciel",
  gradient: "Dégradé",
  temperature: "Température GPU",
  battery: "Batterie souris",
  react: "Réactif au clic",
  audio: "Niveau audio",
  screen: "Bords de l’image",
  off: "Éteint",
};
const model = (color, mode = "fixed") => ({
  colors: Object.fromEntries(Object.keys(names).map((k) => [k, color])),
  levels: {},
  cal: {},
  pixels: {},
  modes: {},
  mode,
  master: 100,
  speed: 45,
  shift: 0,
  second: "#22D7FF",
  locked: [],
  layers: [],
  pausedLayers: [],
});
const defaults = [
  ["Violet", "#A900FF"],
  ["Nuit", "#000000"],
  ["Jeu", "#7749FF", "wave"],
  ["Bureau", "#FFEDD6"],
].map(([name, c, m]) => ({ name, scene: model(c, m), builtin: true }));
let S = {
  version: 1,
  active: "Violet",
  profiles: [],
  scene: model("#A900FF"),
  groups: [],
  rules: [],
  favorites: [],
  recent: [],
  layout: {},
  labels: {},
};
let inv = { devices: [], cam: {}, conflicts: [] },
  status = { devices: [] },
  aura = {}, directSession = {}, camSession = {},
  razer = {},
  imageState = null,
  rearEnabled = false,
  frontState = null,
  osdBusy = false,
  page = "home",
  mode = "desk",
  zones = [],
  selection = [],
  history = [],
  sample = {},
  undo = [],
  last = [],
  ready = false,
  busy = false,
  moving = false,
  hidden = false,
  mini = false,
  boot = false,
  muted = false,
  ambient = null,
  stream = null,
  ruleLive = null,
  pulse = 0;
const scene = () => S.scene,
  profiles = () => [...defaults, ...S.profiles],
  label = (k) => S.labels[k] || names[k],
  target = () => selection.find(allow) ?? selection[0],
  raw = (k) => scene().colors[k] || "#A900FF";
const allow = (k) => !scene().locked.includes(k),
  picked = () => selection.filter(allow);
let writes = Promise.resolve(), savedSettings = "", pendingSaves = 0, liveSaveTimer;
function save() {
  clearTimeout(liveSaveTimer);
  liveSaveTimer = null;
  const value = clone(S);
  pendingSaves++;
  writes = writes.catch(() => {}).then(async () => {
    try {
      const result = await call("settings.save", { value });
      if (result?.ok) savedSettings = JSON.stringify(value);
      return result;
    } finally { pendingSaves--; }
  });
  return writes;
}
// A confirmed update may close an idle session. Never overwrite an unsaved
// scene, close a confirmation, or interrupt live lighting or sensor work.
window.prepareUpdate = async () => {
  if (!ready || closing || towerStartup || towerAccess === "asking" || installingSetup || busy || liveBusy() || settling() || liveSaveTimer || moving || dlg.open || osdBusy || stream || ambient ||
      rulesBusy || rulePermit || aura.active || camSession.active ||
      sample.kraken_watching || sample.cooling_control?.active?.length || rpc.size || pendingSaves || savedSettings !== JSON.stringify(S) ||
      $("dialog[open]") || window.coolingBusy?.() ||
      ($("#leds") && ($("#leds").value !== String(S.boardLeds || "") ||
        $("#boardMethod").value !== (S.outputMethod || "auto")))) return;
  if (directSession.active) {
    if (!towerPrepared || towerSent) return;
    towerPrepared = false;
    towerAccess = "asking";
    try {
      directSession = await call("direct.stop", {confirm:true});
      if (!directSession.ok || directSession.active || directSession.phase !== "restored")
        throw Error(directSession.message || "Retour de LightingService non confirmé.");
      towerAccess = "recover";
    } catch (error) {
      towerAccess = "paused";
      notify(error.message);
    }
    // The next authenticated request tick rechecks all idle conditions.
    return;
  }
  command("quitForUpdate");
};
const api = {
  call,
  dialog,
  save,
  getSettings: () => S,
  toast: notify,
  sample: () => sample,
  sensorPreview: () => sensorPreview(),
  inventory: () => inv,
  history: () => history,
  razer: () => razer,
  icon: ic,
};
function remember(keys = picked()) {
  undo.push({scene:clone(scene()), keys:Array.isArray(keys) ? [...keys] : picked()});
  if (undo.length > 45) undo.shift();
}
function profileNamed(name) {
  return profiles().find((p) => p.name.toLowerCase() === name.toLowerCase());
}
function normalizeScene(incoming) {
  const next = model("#A900FF");
  for (const k of Object.keys(names)) {
    if (valid(incoming?.colors?.[k])) next.colors[k] = incoming.colors[k];
    if (Number.isFinite(incoming?.levels?.[k])) next.levels[k] = clamp(incoming.levels[k], 0, 100);
    if (Number.isFinite(incoming?.cal?.[k])) next.cal[k] = clamp(incoming.cal[k], -60, 60);
    if (Object.hasOwn(modes, incoming?.modes?.[k])) next.modes[k] = incoming.modes[k];
    if (Array.isArray(incoming?.locked) && incoming.locked.includes(k)) next.locked.push(k);
    if (Array.isArray(incoming?.pausedLayers) && incoming.pausedLayers.includes(k)) next.pausedLayers.push(k);
  }
  if (Object.hasOwn(modes, incoming?.mode)) next.mode = incoming.mode;
  for (const [zone, max] of Object.entries({ board: 120, monitor: 20, ring: 8 })) {
    const p = incoming?.pixels?.[zone];
    if (
      Array.isArray(p) &&
      p.length >= 1 &&
      p.length <= max &&
      (zone !== "ring" || p.length === 8) &&
      p.every(valid)
    )
      next.pixels[zone] = p.slice();
  }
  if (valid(incoming?.second)) next.second = incoming.second;
  for (const [k, max] of [
    ["speed", 100],
    ["master", 100],
    ["shift", 360],
  ])
    if (Number.isFinite(incoming?.[k])) next[k] = clamp(incoming[k], 0, max);
  if (Array.isArray(incoming?.layers))
    next.layers = incoming.layers
      .slice(0, 20)
      .filter((l) => Array.isArray(l?.zones) && valid(l.a) && valid(l.b) && Number.isFinite(l.at))
      .map((l) => ({
        zones: l.zones.filter((k) => Object.hasOwn(names, k)),
        a: l.a,
        b: l.b,
        at: clamp(l.at, 5, 95),
      }));
  return next;
}
function choose(name, live = false) {
  const p = profileNamed(name);
  if (!p) return;
  cancelBoardProfile();
  remember(live ? zones.filter(allow) : []);
  S.scene = normalizeScene(p.scene);
  S.active = p.name;
  muted = false;
  stopStream();
  stopAmbient();
  render();
  if (live) queueLive(current(undo.at(-1).keys), false, true);
}
function setColor(c) {
  if (!valid(c)) return;
  const keys = picked(), sc = scene();
  if (!keys.length) return notify("Sélection verrouillée.");
  if (muted) {
    muted = false;
    nav();
  }
  const light = c !== "#000000";
  if (light && !sc.master) sc.master = 100;
  for (const k of keys) {
    sc.colors[k] = c.toUpperCase();
    if (light && sc.levels[k] === 0) sc.levels[k] = 100;
    if (["off","rainbow","temperature","battery","screen"].includes(sc.modes[k] || sc.mode))
      sc.modes[k] = "fixed";
    if (sc.pixels[k]) sc.pixels[k].fill(sc.colors[k]);
  }
  // Garder les calques éditables sans masquer la couleur choisie.
  for (const k of keys)
    if (!sc.pausedLayers.includes(k) && sc.layers.some(l => l.zones.includes(k))) sc.pausedLayers.push(k);
  if ($("#effect")) $("#effect").value = sc.modes[target()] || sc.mode;
  if ($("#brightness")) {
    const level = selection.length === zones.length ? sc.master : (sc.levels[target()] ?? 100);
    $("#brightness").value = level;
    $("#brightnessVal").textContent = level + "%";
  }
  for (const input of $$("[data-pixel]")) input.value = c;
  updateColor();
  updateAnimation();
  liveScene(keys);
}
function colorFor(k, t = performance.now()) {
  const sc = scene(),
    m = sc.modes[k] || sc.mode;
  if (muted || m === "off") return "#000000";
  const base = raw(k),
    x = (t / 1000) * (0.06 + sc.speed / 125) + sc.shift / 360;
  const phase = x % 1,
    sin = (y) => (1 - Math.cos(y * 2 * Math.PI)) / 2;
  let c = base,
    f = (sc.master * (sc.levels[k] ?? 100)) / 10000;
  if (m === "wave" || m === "gradient")
    c = mix(c, sc.second, sin(x + (m === "wave" ? zones.indexOf(k) * 0.135 : 0)));
  if (m === "breath") f *= 0.08 + 0.92 * sin(x);
  if (m === "rainbow") c = hex(hsv(phase * 360, 1, 1));
  if (m === "react") f *= 0.18 + 0.82 * clamp(1 - (t - pulse) / 900, 0, 1);
  if (m === "temperature" && Number.isFinite(sample.gpu_temp))
    c = mix("#2DE1DA", "#FF3D44", clamp((sample.gpu_temp - 35) / 50, 0, 1));
  if (m === "battery" && Number.isFinite(razer.battery)) c = mix("#FF3641", "#56DF97", razer.battery / 100);
  if (m === "audio" && ambient?.mode === m) f *= 0.08 + 0.92 * ambient.level;
  if (m === "screen" && ambient?.mode === m && valid(ambient.color)) c = ambient.color;
  // A layer replaces the colour outright. Only the top matching one is visible.
  if (sc.layers.length && !sc.pausedLayers.includes(k)) {
    const l = sc.layers.findLast(layer => layer.zones.includes(k));
    if (l) {
      let at = l.at / 100;
      c = mix(l.a, l.b, phase < at ? phase / at : (1 - phase) / (1 - at));
    }
  }
  if (sc.cal[k]) {
    let [h, s, v] = toHSV(c);
    c = hex(hsv(h + sc.cal[k], s, v));
  }
  return hex(rgb(c).map((n) => n * f));
}
function current(keys) {
  let t = performance.now();
  return Object.fromEntries(keys.map((k) => [k, colorFor(k, t)]));
}
// Une seule écriture en vol par contrôleur. Toute nouvelle valeur remplace
// la valeur en attente de sa zone, même si la sélection change entre-temps.
const outputs = new Map();
const liveBusy = () => [...outputs.values()].some(out => out.running);
const settling = () => outputs.get("razer")?.timer || outputs.get("board")?.timer;
let liveKeys = [];
// "paused" exige un choix explicite. "recover" permet seulement de
// reprendre un envoi demandé, sans nouvelle élévation Windows.
let towerAccess = "idle", towerSent = false, closing = false;
let towerStartup = null, towerStartupPending = false, towerPrepared = false, towerError = "";
// These grants belong only to the current process. Loading a profile,
// restoring settings or inserting hardware never grants either permission.
let lightAccess = false, asusConsent = false, sessionRequested = false;
// This flag comes from the native service check, never from a saved profile.
// It only unlocks browsing. Every hardware grant still requires access.session.
const sensorPreview = () => window.chromaSensorsReady === true && !lightAccess;
async function openSession() {
  const access = await call("access.session", {confirm:true});
  if (access?.lights !== true || access.tower !== true ||
      access.cooling?.connected !== true || access.cooling.elevated !== true)
    throw Error("Accès incomplet. Quitte Chroma puis rouvre-le.");
  lightAccess = asusConsent = true;
  if (access.asus) directSession = access.asus;
  // The graph still takes its readings exclusively from the normal sensor tick.
  sample.cooling_control = access.cooling;
  towerStartupPending = true;
  render();
  prepareTowerAtLaunch();
  checkSetup(true);
}
function requestSessionAtStartup() {
  if (!sensorPreview()) return requestSession();
}
function requestSession() {
  if (!ready || hidden || document.hidden || window.chromaSmoke || window.benchmark ||
      closing || lightAccess || sessionRequested || dlg.open) return;
  const optional = sensorPreview();
  const details = (optional
    ? "<p>Le suivi CPU reste disponible sans autorisation. Cet accès permet de commander les LED, dont l’éclairage ASUS, et le refroidissement pour cette session.</p>"
    : "<p>Chroma utilisera les LED, l’éclairage ASUS, les sondes CPU et le moteur de refroidissement pour cette session.</p>") +
    "<p>Aucune couleur ni courbe ne sera appliquée à l’ouverture. Le contrôle direct peut suspendre l’éclairage ASUS ou le service NZXT CAM.</p>";
  if (!window.chromaNeedsUac) {
    dialog("Autoriser les accès de Chroma ?", details, "Autoriser", openSession, {quitOnCancel:!optional});
    return;
  }
  // Windows supplies the only consent button. Keep the editor inert even if
  // the user reopens the tray while the worker is still starting.
  sessionRequested = true;
  dialog("Autorisation Windows en cours", details, null, null, {quitOnCancel:!optional});
  return openSession().then(() => dlg.close()).catch(error => {
    if (optional) {
      dlg.close();
      notify(error.message);
      return;
    }
    $("#modalError").textContent = error.message;
    if (!lightAccess) return window.requestClose(true);
  }).finally(() => {
    if (optional) sessionRequested = false;
  });
}
// After a manual hand-back the user must explicitly resume the tower. This
// reuses the running session and never triggers another Windows prompt.
async function resumeTower() {
  if (!lightAccess || asusConsent) return;
  if (closing || aura.active || busy || liveBusy() || settling())
    throw Error("Attends la fin des envois ou libère la session Aura.");
  asusConsent = (await call("access.tower", {enabled:true, confirm:true})).tower === true;
  if (!asusConsent) throw Error("Accès ASUS non autorisé.");
  towerAccess = "idle";
  towerError = "";
  towerStartupPending = true;
  await prepareTowerAtLaunch();
  render();
  notify("Accès ASUS rétabli. Choisis une couleur ou utilise Renvoyer.");
}
const automaticTower = session => ["relay", "direct", "session"].includes(session.access);
const canAcquireTower = () => lightAccess && asusConsent && dashboardVisible() && !closing && !aura.active && !stream &&
  !installingSetup && zones.includes("board") && allow("board");
// Après accord explicite uniquement. Ne pas prendre la main après une restitution
// volontaire, pendant une diffusion, ou pour une simple détection à chaud.
function prepareTowerAtLaunch() {
  if (!towerStartupPending || !ready || !dashboardVisible()) return;
  towerStartupPending = false;
  if (window.chromaSmoke || window.benchmark || S.autoTower !== true ||
      towerAccess !== "idle" || !canAcquireTower() || directSession.active) return;
  towerStartup = (async () => {
    let board = status.devices.find(d => d.id === "board");
    if (!board) {
      const check = await call("rgb.check", {target:"board"});
      board = check.devices.find(d => d.id === "board");
    }
    if (!canAcquireTower() || towerAccess !== "idle" || directSession.active ||
        !board?.detected || !board.needsExclusive || board.conflicts?.length !== 1 ||
        board.conflicts[0] !== "ASUS LightingService") return;
    await acquireTower(automaticTower(directSession), true);
    towerPrepared = !!directSession.active;
  })()
    .catch(error => notify(error.message))
    .finally(() => {
      towerStartup = null;
      previewStatus();
      paintSetup();
    });
  return towerStartup;
}
async function acquireTower(silent = false, forColor = false) {
  if (!lightAccess || !asusConsent) throw Error("Pour réactiver la suspension ASUS, choisis Reprendre la tour.");
  if (installingSetup) throw Error("Installation ASUS en cours. Réessaie après l’installation.");
  towerError = "";
  towerPrepared = false;
  towerAccess = "asking";
  previewStatus();
  let started = false, retryable = automaticTower(directSession);
  try {
    const lease = await call("direct.start", silent ? {confirm:true, silent:true} : {confirm:true});
    retryable = automaticTower(lease);
    if (!lease.ok || (!lease.active && lease.phase !== "available")) {
      directSession = lease;
      throw Error(lease.message || "Accès ASUS indisponible.");
    }
    started = lease.started ?? (!!lease.active && !directSession.active);
    if (started) towerSent = false;
    directSession = lease;
    // L'interface peut être absente du premier inventaire après l'arrêt du service.
    // Ne jamais faire dépendre la prise de contrôle de la tour d'une sonde NZXT.
    for (let retries = 0; retries < 6; retries++) {
      let board = lease.board;
      try {
        if (!board) {
          const check = await call("rgb.check", {target:"board"});
          board = check.devices.find(d => d.id === "board");
        }
      } catch (error) {
        if (retries === 5) throw error;
      }
      if (forColor && !canAcquireTower())
        throw Error("Sélection ou accès à la tour modifié pendant la demande.");
      if (board?.ready && !board.conflicts?.length) {
        status.devices = [...status.devices.filter(d => d.id !== "board"), board];
        towerAccess = lease.active ? "active" : "idle";
        if ($("#asusPanel")) $("#asusPanel").innerHTML = asusControls();
        if ($(".lightbar")) $(".lightbar").outerHTML = lightsToolbar();
        return;
      }
      if (retries === 5 || board?.conflicts?.some(c => c !== "ASUS LightingService"))
        throw Error(board?.message || "Aucune interface USB disponible pour la tour.");
      await new Promise(resolve => setTimeout(resolve, 150));
    }
  } catch (error) {
    towerError = error.message;
    if (started) {
      const restored = await call("direct.stop", {confirm:true}).catch(() => null);
      if (restored) directSession = restored;
      if (!restored?.ok || restored.active) {
        towerAccess = "paused";
        towerError += " Vérifie le retour de LightingService.";
        throw Error(towerError);
      }
    }
    towerAccess = retryable ? "recover" : "paused";
    throw error;
  }
}
function liveScene(keys = picked()) {
  queueLive(current(keys));
}
function cancelBoardProfile() {
  const out = outputs.get("board");
  if (!out) return;
  if (out.pending.get("board")?.options.boardGen1) out.pending.delete("board");
  clearTimeout(out.timer);
  out.timer = null;
  out.final.clear();
  // Le maintien natif survit à la réponse USB. Une confirmation en vol
  // peut déjà l’avoir démarré, même si sa réponse ne nous est pas parvenue.
  if (out.maintained || (out.gen1?.canMaintain && !out.gen1.cancelled))
    command("rgb.cancelProfile");
  if (out.gen1) out.gen1.cancelled = true;
  if (out.maintained?.boardMaintained) {
    out.maintained.boardMaintained = false;
    out.maintained.message = "Dernière couleur envoyée. Maintien du ruban arrêté.";
  }
  out.maintained = null;
}
function boardRefreshFailed({boardRefreshError, boardRefreshId}) {
  const out = outputs.get("board");
  const receipt = out?.maintained;
  if (!receipt || (receipt.boardRefreshId != null && boardRefreshId !== receipt.boardRefreshId)) return;
  out.maintained = null;
  towerError = boardRefreshError;
  last = [...last.filter(r => r.zone !== "board"), {...receipt, boardMaintained:false,
    ok:false, verified:false, status:"error", message:towerError}];
  previewStatus();
}
function queueLive(colors, quick = false, profile = false) {
  if (!ready || closing || window.chromaSmoke) return;
  // The working scene is local in either mode. A preview must not depend
  // on authorising physical output to survive a restart.
  clearTimeout(liveSaveTimer);
  liveSaveTimer = setTimeout(() => save().catch(e => notify(e.message)), 350);
  if (!lightAccess) {
    previewStatus();
    return;
  }
  const keys = Object.keys(colors).filter(k => zones.includes(k) && allow(k) &&
    (k !== "monitor" || rearEnabled) && valid(colors[k]));
  if (!keys.length) return;
  if (stream) stopStream();
  liveKeys = keys;
  const changed = new Set();
  for (const k of keys) {
    if (k === "board") cancelBoardProfile();
    const viaSdk = aura.active && (k === "monitor" || k === "board");
    const id = viaSdk ? "aura" : ["ring","logo"].includes(k) ? "kraken" :
      ["mouse","keyboard","dock"].includes(k) ? "razer" : k;
    if (!outputs.has(id)) outputs.set(id, {id, pending:new Map(), final:new Map(), running:false});
    const out = outputs.get(id);
    const sc = scene(), scale = sc.master * (sc.levels[k] ?? 100) / 10000;
    const pixels = !quick && !muted && (sc.modes[k] || sc.mode) !== "off" && sc.pixels[k]
      ? sc.pixels[k].map(c => hex(rgb(c).map(n => n * scale))) : null;
    const options = directOptions(k === "board", pixels && S.outputMethod === "static" ? "auto" : S.outputMethod);
    if (profile && id === "board" && options.boardGen1) options.boardProfile = true;
    const entry = {color:colors[k], pixels, options, generation:zoneGeneration.get(k)};
    out.pending.set(k, entry);
    if (id === "razer") {
      clearTimeout(out.timer);
      out.timer = null;
      out.final.set(k, entry);
    }
    changed.add(out);
  }
  for (const out of changed) if (!out.running) drainOutput(out);
  previewStatus();
}
// A reply can be partial. Never promote a missing, repeated or unrelated
// result to "sent", or keep the previous successful readback in its place.
function zoneResults(colors, results) {
  return Object.entries(colors).map(([zone, color]) => {
    const matches = Array.isArray(results) ? results.filter(r => r?.zone === zone) : [];
    const item = matches[0];
    if (matches.length !== 1 || typeof item.ok !== "boolean" ||
        (item.color != null && (!valid(item.color) || item.color.toUpperCase() !== color.toUpperCase()))) {
      return {zone, color, status:"error", ok:false, verified:false,
        message:"Réponse du contrôleur incomplète. Vérifie la zone avant de réessayer."};
    }
    return {...item, color, verified:item.ok && item.verified === true};
  });
}
const zoneGeneration = new Map();
async function drainOutput(out, settled = false) {
  out.running = true;
  let attempts = 0;
  try {
    if (out.id === "board" && towerStartup) {
      await towerStartup;
      if (!canAcquireTower()) out.pending.clear();
    }
    while (out.pending.size) {
      const batch = [...out.pending].filter(([k, entry]) => lightAccess &&
        entry.generation === zoneGeneration.get(k) && zones.includes(k) && allow(k) &&
        (k !== "monitor" || rearEnabled));
      out.pending.clear();
      if (!batch.length) break;
      const colors = {}, pixels = {}, options = {};
      for (const [k, entry] of batch) {
        colors[k] = entry.color;
        if (entry.pixels) pixels[k] = entry.pixels;
        Object.assign(options, entry.options);
      }
      const start = performance.now();
      let results;
      if (out.id === "board" && options.boardGen1) {
        out.gen1 = batch[0][1];
        out.gen1.canMaintain = options.boardProfile || settled;
      }
      try {
        // Après un refus, bloquer seulement une nouvelle élévation. La carte
        // peut avoir été libérée entre deux choix de couleur.
        if ((out.id === "aura" || S.outputMethod === "fixed") && pixels.board)
          throw Error("Le ruban LED par LED nécessite le mode direct de la tour.");
        if (out.id === "aura" && pixels.monitor)
          throw Error("La personnalisation LED par LED nécessite l’accès USB direct.");
        const reply = out.id === "aura"
          ? await call("aura.apply", {colors, confirm:true})
          : await call("rgb.live", {colors, pixels, confirm:true, settled, ...options});
        results = zoneResults(colors, reply?.results);
        results = results.filter((_, i) => !batch[i][1].cancelled && batch[i][1].generation === zoneGeneration.get(batch[i][0]));
        if (out.id === "board" && results.some(r => r.zone === "board" && r.status === "exclusiveRequired")) {
          towerSent = false;
          const entry = batch[0][1];
          if (!asusConsent)
            throw Error("ASUS contrôle la tour. Choisis Reprendre la tour.");
          if (towerAccess === "paused")
            throw Error(towerError || "ASUS contrôle la tour. Utilise Renvoyer pour réactiver son accès.");
          if (!canAcquireTower() || towerAccess === "asking")
            throw Error("Accès à la tour suspendu. Réessaie depuis l’éditeur.");
          // Une deuxième perte sur la même couleur, y compris au moment de
          // fixer le ruban, ne doit pas entretenir une boucle de reprises.
          if (entry.recovered || attempts >= 2) {
            towerAccess = "recover";
            throw Error(directSession.ok === false && directSession.message ||
              "ASUS a repris le contrôle de la tour. Vérifie le relais dans Paramètres.");
          }
          const recovery = settled || towerAccess !== "idle" || attempts > 0;
          attempts++;
          try {
            await acquireTower(recovery || automaticTower(directSession), true);
          } catch (error) {
            if (towerAccess !== "recover" || attempts >= 2 || !canAcquireTower()) throw error;
            // Une transition du service peut se terminer pendant ce délai.
            // Repasser par rgb.live pour revérifier tous les conflits.
            await new Promise(resolve => setTimeout(resolve, 350));
            if (towerAccess !== "recover" || !canAcquireTower()) throw error;
          }
          if (entry.cancelled) {
            settled = false;
            continue;
          }
          const latest = out.pending.get("board") || entry;
          if (recovery && towerAccess === "active") latest.recovered = true;
          out.pending.set("board", latest);
          // Après la reprise, la carte exige une trame complète, même si
          // l'échec concernait seulement la confirmation Gen1 à +300 ms.
          settled = false;
          continue;
        }
      } catch (error) {
        results = batch.filter(([k, entry]) => !entry.cancelled && entry.generation === zoneGeneration.get(k))
          .map(([zone]) => ({zone, color:colors[zone], status:"error", ok:false, message:error.message}));
      } finally {
        out.gen1 = null;
      }
      for (const result of results) {
        if (result.zone === "board" && result.ok) {
          towerError = "";
          towerPrepared = false;
        }
        if (result.zone === "board" && out.id === "board") {
          const sent = result.ok && result.status === "sent";
          if (directSession.active) towerSent = sent;
          if (sent && options.boardGen1 && result.boardMaintained !== false &&
              (result.boardMaintained || result.profileRepeated || settled))
            out.maintained = result;
        }
        if (result.zone === "monitor" && result.ok && Number.isInteger(result.ledCount) &&
            result.ledCount > 0 && result.ledCount <= 20) monitorLeds = result.ledCount;
        last = [...last.filter(r => r.zone !== result.zone), result];
        // Après la commutation Gen1, réaffirmer une seule fois la dernière
        // trame sur le canal ARGB, sans relancer la commutation de la prise.
        if (out.id === "board" && result.zone === "board" && result.ok && result.status === "sent" &&
            options.boardGen1 && !result.profileRepeated && !result.boardMaintained && !settled && !out.pending.size && !aura.active) {
          out.final.set("board", batch[0][1]);
        }
        if (result.verified && out.id === "razer") {
          ++razerRead;
          const item = {zone:result.zone, ready:true, effect:"Static", brightness:100, rgb:rgb(result.color || colors[result.zone])};
          razer.lights = {...razer.lights, [result.zone]:item};
          razer.lastRead = [...(razer.lastRead || []).filter(r => r.zone !== result.zone), item];
          razer.ready = ["mouse","keyboard","dock"].every(k => razer.lights[k]?.ready);
        }
      }
      settled = false;
      const wait = 32 - (performance.now() - start);
      if (wait > 0) await new Promise(resolve => setTimeout(resolve, wait));
    }
  } finally {
    out.running = false;
    // Les trames temporaires ne sont pas relues comme couleur fixe par les
    // appareils Razer. Ne fixer et vérifier que la dernière couleur au repos.
    if (out.final.size) {
      out.timer = setTimeout(() => {
        out.timer = null;
        if (out.id === "board" && (aura.active || stream || towerAccess === "paused")) {
          out.final.clear();
          return;
        }
        out.pending = out.final;
        out.final = new Map();
        drainOutput(out, true);
      }, out.id === "board" ? 300 : 500);
    }
    previewStatus();
  }
}
function paint() {
  if (!dashboardVisible()) return;
  const root = document.documentElement, now = performance.now();
  for (const k of zones) {
    const value = colorFor(k, now);
    if (root.style.getPropertyValue("--z-" + k) !== value) root.style.setProperty("--z-" + k, value);
  }
}
let animator;
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
function needsAnimation() {
  if (!dashboardVisible() || muted || reducedMotion.matches || !["home", "studio", "display"].includes(page))
    return false;
  const sc = scene();
  return zones.some(k => {
    const effect = sc.modes[k] || sc.mode;
    if (effect === "off") return false;
    if (!sc.pausedLayers.includes(k) && sc.layers.some(layer => layer.zones.includes(k))) return true;
    if (effect === "react") return performance.now() - pulse < 900;
    if (effect === "audio" || effect === "screen") return ambient?.mode === effect;
    return ["breath", "wave", "rainbow", "gradient"].includes(effect);
  });
}
function updateAnimation() {
  if (needsAnimation()) {
    if (animator == null) animator = setInterval(tick, 66);
  } else if (animator != null) {
    clearInterval(animator);
    animator = null;
  }
}
function tick() {
  // Paint the final value when a pulse ends, then let the view sleep.
  paint();
  updateAnimation();
}
reducedMotion.addEventListener("change", updateAnimation);
function dialog(title, body, ok = "Continuer", callback, {quitOnCancel = false} = {}) {
  if (dlg.open && !lightAccess) return;
  if (dlg.open) dlg.close();
  dlg.setAttribute("aria-label", title);
  const cancel = quitOnCancel ? button("quit", null, "Quitter") : button("close", null, "Annuler");
  const actions = ok ? cancel + '<button class="primary" type="submit">' + esc(ok) + "</button>"
    : quitOnCancel ? cancel : button("close", null, "Fermer", "primary");
  dlg.innerHTML = `<form class="stack"><div class="spread"><h2>${esc(title)}</h2>${quitOnCancel ? "" : button("close", "X", "Fermer", "sq flat")}</div><div class="dialog-body stack">${body}</div><footer><div class="warn sm" id="modalError" role="status"></div><div class="actions">${actions}</div></footer></form>`;
  dlg.showModal();
  dlg.oncancel = (e) => {
    if (dlg.querySelector("[type=submit]:disabled")) return e.preventDefault();
    if (quitOnCancel) {
      e.preventDefault();
      window.requestClose(true);
    }
  };
  dlg.querySelector("form").onsubmit = async (e) => {
    e.preventDefault();
    const submit = dlg.querySelector("[type=submit]");
    if (!submit || submit.disabled) return;
    submit.disabled = true;
    const same = dlg.firstChild;
    same.inert = true;
    try {
      if ((await callback?.()) !== false && same === dlg.firstChild) dlg.close();
    } catch (err) {
      $("#modalError").textContent = err.message;
    } finally {
      submit.disabled = false;
      same.inert = false;
    }
  };
}
const range = (id, label, v, max = 100, min = 0, unit = "%") =>
  `<div><div class="spread"><label for="${id}">${esc(label)}</label><small id="${id}Val">${v}${unit}</small></div><input type="range" id="${id}" value="${v}" min="${min}" max="${max}"></div>`;
function bindRange(id, fn, unit = "%", keys = picked) {
  let el = $("#" + id);
  if (!el) return;
  el.onpointerdown = remember;
  el.oninput = () => {
    $("#" + id + "Val").textContent = el.value + unit;
    fn(+el.value);
    updateAnimation();
    paint();
    liveScene(keys());
  };
}
const swatch = (c) => `<span class="sw" style="background:${valid(c) ? c : "#888"}"></span>`;
// La sélection sert aux actions groupées. Chaque cadenas garde sa propre cible.
function zoneRow(k, detail = false) {
  const selected = selection.includes(k), locked = !allow(k);
  const name = esc(label(k));
  const toggle = (locked ? "Déverrouiller " : "Verrouiller ") + name;
  const value = detail
    ? `${ic(icons[k])}<span class="grow break">${name}<small>${esc(inv.devices.find((d) => d.zones.includes(k))?.name)}</small></span>${swatch(raw(k))}<span class="mono" data-hex="${k}">${raw(k)}</span>`
    : `<span class="sw" style="background:var(--z-${k})"></span><span class="break">${name}</span>`;
  return `<div class="zone-row${selected ? " selected" : ""}">
    <button data-zone="${k}" aria-pressed="${selected}" class="${selected ? "selected" : ""}" title="${name}">${value}</button>
    <button class="flat sq zone-lock" data-act="lockZone:${k}" aria-label="${toggle}" title="${toggle}" aria-pressed="${locked}">${ic(locked ? "Lock" : "LockOpen", 16)}</button>
  </div>`;
}
const chip = (k) => zoneRow(k);
function nav() {
  const buttons = Object.entries(pages).map(([key, [i, title]]) =>
    button("nav:" + key, i, title, page === key ? "active" : ""),
  );
  $("#menu").innerHTML = buttons.slice(0, 6).join("");
  $("#sub").innerHTML = buttons.slice(6).join("");
  $("#rail nav .active")?.setAttribute("aria-current", "page");
  $("#engine").innerHTML = `<div class="row"><i class="dot"></i><span>Moteur local</span></div>`;
  const lead = {
    home: `${inv.devices.length} périphérique${inv.devices.length > 1 ? "s" : ""}  ·  ${zones.length} zone${zones.length > 1 ? "s lumineuses" : " lumineuse"}`,
    studio: "Scène et effets par zone",
    cooling: inv.board,
    profiles: "Scènes locales et règles automatiques",
    monitor: "Mesures locales toutes les 3 secondes",
    display: "Logo en façade, projection sous le pied et image",
    diagnostic: "Détection, connexions et services",
    migration: "Profils constructeurs et autonomie",
    settings: "Apparence, démarrage et connexions",
  };
  $("#head").innerHTML =
    `<div><h1>${pages[page][1]}</h1><div class="lead">${esc(lead[page])}</div></div><div class="row">
    ${button("undo", "Undo2", "Annuler la dernière modification", "sq flat")}
    <div class="quick-profile">${ic("Layers", 16)}<select id="quick" aria-label="Activer un profil lumineux">${profiles()
      .map((p) => `<option ${p.name === S.active ? "selected" : ""}>${esc(p.name)}</option>`)
      .join("")}</select></div>
    ${button("save", "Save", "Enregistrer sous…", "sq")}
    ${lightAccess ? button("toggle", "Power", muted ? "Rallumer les LED" : "Éteindre les LED", muted ? "active" : "")
      : sensorPreview() ? button("authorizeControls", "Lock", "LED et refroidissement", "primary") : ""}</div>`;
  $("#quick").onchange = (e) => choose(e.target.value, true);
}
function selectZone(k, multi) {
  if (!zones.includes(k) || moving) return;
  if (multi && selection.includes(k) && selection.length > 1) selection = selection.filter((v) => v !== k);
  else if (multi && !selection.includes(k)) selection.push(k);
  else selection = [k];
  render();
}
function updateColor() {
  paint();
  if (!target()) return;
  let c = raw(target()),
    [h, s, v] = toHSV(c);
  if ($("#hex")) {
    $("#hex").value = c;
    $("#color").value = c;
    $("#wheel").setAttribute("aria-valuenow", Math.round(h));
    $("#wheel").setAttribute("aria-valuetext", `${Math.round(h)}°, saturation ${Math.round(s * 100)} %`);
    for (const sw of $$(".inspector .swatches button"))
      sw.setAttribute("aria-pressed", sw.title.toUpperCase() === c.toUpperCase());
    for (const value of $$("[data-hex]")) {
      value.textContent = raw(value.dataset.hex);
      value.previousElementSibling.style.background = value.textContent;
    }
    for (const value of $$("[data-rig-hex]")) value.textContent = raw(value.dataset.rigHex);
    $("#wheel i").style.cssText =
      `left:${50 + 49 * s * Math.sin((h * Math.PI) / 180)}%;top:${50 - 49 * s * Math.cos((h * Math.PI) / 180)}%;background:${c}`;
    $("#wheel").style.setProperty("--value", Math.max(0.22, v));
    $("#brightness").style.setProperty("--tint", c);
  }
}
function inspector() {
  const k = target(),
    s = scene();
  if (!k) return "";
  return `<section class="card inspector">
 <div class="spread"><div><div class="cap">${selection.length === zones.length ? "Synchronisation générale" : selection.length + " zone" + (selection.length > 1 ? "s" : "") + " sélectionnée" + (selection.length > 1 ? "s" : "")}</div><h2>${selection.length > 1 ? (selection.length === zones.length ? "Toutes les zones" : "Sélection multiple") : esc(label(k))}</h2></div>${button("lock", allow(k) ? "LockOpen" : "Lock", allow(k) ? "Verrouiller la sélection" : "Déverrouiller la sélection", "flat sq")}</div>
 <div class="spread"><label for="effect">Effet</label><select id="effect">${choices(modes, s.modes[k] || s.mode)}</select></div>
 <div class="dial"><div class="wheel" id="wheel" role="slider" aria-label="Teinte et saturation" tabindex="0" aria-valuemin="0" aria-valuemax="360" aria-valuenow="${Math.round(toHSV(raw(k))[0])}"><i></i></div></div>
 <div class="row"><div class="color-code"><input type="color" id="color" aria-label="Choix de la couleur"><input class="hex" id="hex" aria-label="Couleur hexadécimale" maxlength="7" spellcheck="false"></div>${button("rgb", null, "RVB / TSV", "small")}${button("favorite", "Star", "Favoris", "sq flat")}</div>
 <div class="swatches">${[...new Set([...S.favorites, ...palette])]
   .slice(0, 9)
   .map(
     (c) =>
       `<button data-act="color:${c}" style="background:${c}" title="${c}" aria-label="${c}"></button>`,
   )
   .join("")}</div>
 ${range("brightness", selection.length === zones.length ? "Luminosité générale" : "Luminosité des zones", selection.length === zones.length ? s.master : (s.levels[k] ?? 100))}
 <div class="spread sync-line"><small id="sync" role="status" class="row"></small>${button("nav:studio", "SlidersHorizontal", "Studio", "small flat")}</div>
 ${lightAccess ? `<div class="bottom">${button("resend", "RefreshCw", "Renvoyer")}${button("test", "Timer", "Tester 10 s")}${button("report", "ClipboardList", "Détail des envois", "sq flat")}</div>` : ""}</section>`;
}
function needsTowerAccess() {
  return !automaticTower(directSession) &&
    !aura.active && !directSession.active && towerAccess === "idle" &&
    status.devices.some(d => d.id === "board" && d.needsExclusive);
}
function previewStatus() {
  const sync = $("#sync");
  const note = $("#liveNote");
  if (!sync && !note) return;
  const dark = muted || scene().master === 0;
  const relevant = last.filter(r => liveKeys.includes(r.zone));
  const failed = relevant.filter(r => !r.ok);
  const towerFailed = failed.some(r => r.zone === "board");
  const state = !lightAccess ? "Aperçu · aucun envoi lumineux" : towerAccess === "asking" ? "Accès à l’éclairage de la tour…" :
    stream ? "Diffusion active" : liveBusy() ? "Envoi en direct…" : settling() ? "Confirmation en attente…" :
    towerFailed && towerAccess === "paused" ? "Accès tour en pause · Renvoyer pour reprendre" :
    (towerFailed || picked().includes("board")) && towerError ? towerError :
    towerFailed && towerAccess === "recover" ? "Tour indisponible · voir le détail des envois" :
    failed.length ? failed.map(r => label(r.zone)).join(", ") + " · échec" :
    relevant.length !== liveKeys.length ? "Envoi non confirmé" :
    muted ? "Extinction demandée" : dark ? "Luminosité à 0 %" :
    picked().includes("board") && needsTowerAccess() ? "Tour · accès à rétablir" :
    liveKeys.includes("board") && last.some(r => r.zone === "board" && r.ok && !r.verified)
      ? "Tour · envoi USB sans relecture" :
    relevant.length ? relevant.every(r => r.verified) ? "Couleur relue en USB" : "Envoi sans relecture complète" :
    directSession.active ? "Tour prête · USB direct" : "Couleurs en direct";
  if (sync) {
    const kind = !lightAccess ? "preview" : dark || failed.length || state === towerError ||
      relevant.length !== liveKeys.length ? "amber" : relevant.some(r => !r.verified) ? "preview" : "";
    sync.innerHTML = `<i class="dot ${kind}"></i>${esc(state)}`;
    sync.title = failed.map(r => r.message).join(" ");
  }
  if (note) note.textContent = !liveBusy() && failed.length ? failed[0].message : state;
}
function bindInspector() {
  if (!target()) return;
  previewStatus();
  $("#effect").onchange = (e) => {
    remember();
    for (const k of picked()) scene().modes[k] = e.target.value;
    if (muted && e.target.value !== "off") {
      muted = false;
      nav();
    }
    paint();
    updateAnimation();
    liveScene();
    if (["audio", "screen"].includes(e.target.value)) startAmbient(e.target.value);
  };
  const wheel = $("#wheel");
  const pick = (e) => {
    const box = wheel.getBoundingClientRect(),
      x = (e.clientX - box.left) / box.width - 0.5,
      y = (e.clientY - box.top) / box.height - 0.5;
    setColor(hex(hsv((Math.atan2(x, -y) * 180) / Math.PI, Math.min(1, Math.hypot(x, y) * 2), 1)));
  };
  wheel.onpointerdown = (e) => {
    remember();
    wheel.setPointerCapture(e.pointerId);
    pick(e);
  };
  wheel.onpointermove = (e) => {
    if (wheel.hasPointerCapture(e.pointerId)) pick(e);
  };
  wheel.onpointerup = recent;
  wheel.onkeydown = (e) => {
    if (!e.key.startsWith("Arrow")) return;
    e.preventDefault();
    const [h, s, v] = toHSV(raw(target()));
    setColor(
      hex(
        hsv(
          h + (e.key === "ArrowRight" ? 4 : e.key === "ArrowLeft" ? -4 : 0),
          clamp(s + (e.key === "ArrowUp" ? 0.05 : e.key === "ArrowDown" ? -0.05 : 0), 0, 1),
          v,
        ),
      ),
    );
  };
  $("#hex").onfocus = () => remember();
  $("#hex").oninput = (e) => {
    let c = e.target.value.trim();
    if (!c.startsWith("#")) c = "#" + c;
    if (valid(c)) {
      setColor(c);
      recent();
    }
  };
  $("#hex").onchange = (e) => {
    if (!valid(e.target.value)) {
      notify("Utilise le format #A900FF");
      updateColor();
    }
  };
  $("#color").onpointerdown = remember;
  $("#color").oninput = (e) => setColor(e.target.value);
  $("#color").onchange = recent;
  bindRange("brightness", (v) => {
    if (v > 0 && muted) {
      muted = false;
      nav();
    }
    if (selection.length === zones.length) scene().master = v;
    else for (let k of picked()) scene().levels[k] = v;
    previewStatus();
  });
  updateColor();
}
function recent() {
  S.recent = [...new Set([raw(target()), ...S.recent])].slice(0, 10);
}
function rig() {
  const area = $(".stage");
  if (!area) return;
  const svg = area.querySelector("svg");
  let drag;
  svg.onpointerdown = (e) => {
    if (!moving) return;
    const g = e.target.closest("[data-place]");
    if (!g) return;
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse()),
      m = g.transform.baseVal.getItem(0).matrix;
    drag = { g, x: m.e - p.x, y: m.f - p.y };
    svg.setPointerCapture(e.pointerId);
  };
  svg.onpointermove = (e) => {
    if (!drag) return;
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
    const x = clamp(Math.round(p.x + drag.x), -20, 745),
      y = clamp(Math.round(p.y + drag.y), -8, 458);
    drag.g.setAttribute("transform", `translate(${x} ${y})`);
    S.layout[drag.g.dataset.place] = [x, y];
  };
  svg.onpointerup = () => {
    if (drag) {
      drag = null;
      save();
    }
  };
}
function managersPanel() {
  const managers = inv.conflicts.filter(c => c.installed || c.running);
  const capabilities = {lighting: "Éclairage", cooling: "Ventilation"};
  const rows = managers.map(c => {
    const roles = (c.capabilities || []).map(k => capabilities[k]).filter(Boolean);
    const state = c.running ? "Actif" : c.known === false ? "Activité inconnue" : "Installé";
    return `<div class="row"><i class="dot ${c.running ? "amber" : ""}"></i>
      <div class="grow"><b>${esc(c.name)}</b> <small>${esc(c.version)}</small>
        <p class="sm accent">${esc(roles.join(" · "))}</p><small>${esc(c.detail)}</small></div>
      <small>${state}</small></div>`;
  }).join("");
  const partial = inv.conflicts.some(c => c.known === false);
  return `<section class="pad stack"><h2>Gestionnaires détectés</h2>
    ${rows || "<p>Aucun logiciel de gestion reconnu.</p>"}
    ${partial ? '<small class="warn">Accès limité à certains services Windows.</small>' : ""}
    <small>Les fonctions dépendent du matériel connecté. Un logiciel actif ne garantit pas la prise en charge d’un appareil. Conserve la régulation des ventilateurs en service.</small></section>`;
}
function home() {
  if (!zones.length) {
    main.innerHTML = `<div class="stack"><section class="pad stack"><h2>Aucune zone RGB pilotable détectée</h2><p>Le diagnostic recense aussi les appareils sans commande directe.</p><div class="row">${button("refresh", "RefreshCw", "Actualiser")}${button("nav:diagnostic", null, "Diagnostic")}</div></section>${managersPanel()}</div>`;
    return;
  }
  const list =
    mode === "list"
      ? `<div class="zone-list">${zones.map((k) => zoneRow(k, true)).join("")}</div>`
      : `<div class="stage${moving ? " moving" : ""}">${drawRig(zones, mode === "tower" ? {} : S.layout, mode === "tower", hasDisplay() && !rearEnabled, moving)}
        <div class="tip">${moving ? "Glisse un appareil pour le déplacer" : mode === "tower" ? "Schéma · câblage à identifier" : "Ctrl + clic pour sélectionner plusieurs zones"}</div></div>`;
  main.innerHTML = `<div class="home"><section class="plot">
 <div class="plotbar"><div class="segments">${[
   ["desk", "Monitor", "Bureau"],
   ["tower", "PcCase", "Tour"],
   ["list", "List", "Liste"],
 ]
   .map(
     ([k, i, t]) =>
       `<button data-act="mode:${k}" aria-pressed="${mode === k}" class="${mode === k ? "active" : ""}">${ic(i, 16)}${t}</button>`,
   )
   .join("")}</div>
 <div class="row">${mode === "desk" ? button("move", "Move", "Déplacer les appareils", "sq " + (moving ? "active" : "flat")) : ""}${button("all", "Link2", "Tout synchroniser", "small")}</div></div>
 ${list}
 ${lightsToolbar()}
 ${mode === "list" ? "" : `<div class="zones">${zones.map(chip).join("")}</div>`}
 </section>${inspector()}</div>`;
  bindInspector();
  rig();
}
let monitorLeds = 0;
function perLed(k) {
  if (!["monitor", "board", "ring"].includes(k) || selection.length !== 1) return "";
  const count = k === "ring" ? 8 : k === "board" ? S.boardLeds : monitorLeds,
    arr = scene().pixels[k];
  const msg =
    k === "monitor"
      ? "Le nombre de LED sera connu après le premier envoi direct confirmé par le contrôleur."
      : k === "board"
        ? "Renseigne la longueur de la chaîne ARGB dans Paramètres."
        : "Anneau de huit LED.";
  return `<section class="pad stack"><div class="spread"><h3>LED par LED · ${esc(label(k))}</h3>${count || arr ? button("pixel", arr ? "X" : "Plus", arr ? "Uniformiser" : "Personnaliser", "small") : ""}</div><small>${count ? count + " LED · Couleurs fixes en accès direct." : msg} ${aura.active && k !== "ring" ? "Quitte la session Aura pour utiliser ce réglage." : ""}</small>
   ${
     arr
       ? `<div class="wrap">${arr.map((c, i) => `<label class="stack" style="gap:2px;align-items:center"><input aria-label="LED ${i + 1}" type="color" data-pixel="${i}" value="${c}"><small>${i + 1}</small></label>`).join("")}</div>
   <div class="wrap">${button("reverse", "RotateCcw", "Inverser le sens", "small")}${button("fill", "Palette", "Dégradé", "small")}</div>`
       : ""
   }</section>`;
}
function studio() {
  if (!zones.length) return home();
  const sc = scene(),
    k = target(),
    m = sc.modes[k] || sc.mode;
  main.innerHTML = `<div class="home"><div class="stack">
  <section class="pad stack"><div class="spread"><h2>Groupes et zones</h2>${button("all", "Link2", "Tout synchroniser", "small")}</div><div class="zones" style="padding:0">${zones.map(chip).join("")}</div>
  <div class="wrap">${S.groups.map((g, i) => button("groupPick:" + i, "Layers", g.name, "small") + button("ungroup:" + i, "X", "Retirer ce groupe", "sq flat")).join("")}${button("group", "Plus", "Grouper", "small")}${button("rename", "Pencil", "Renommer", "small")}</div></section>
  <section class="pad stack"><div class="spread"><h2>Animation</h2>${button("stream", stream ? "Pause" : "Play", stream ? "Arrêter" : "Diffuser…", "small")}</div>
  <div class="row">${zones.map((k) => `<div class="grow" title="${esc(label(k))}" style="height:34px;background:var(--z-${k});border-radius:8px"></div>`).join("")}</div>
  <p class="muted sm">${lightAccess ? "Les réglages envoient la couleur de l’instant." : "Aperçu local · aucun envoi."} Une session Aura est nécessaire pour diffuser les animations.</p>
  ${["screen", "audio"].includes(m) ? button("ambient", ambient ? "Pause" : "Play", ambient ? "Couper la source" : "Activer la source locale") : ""}
  <div class="grid2">${range("speed", "Vitesse", sc.speed)}${range("shift", "Décalage", sc.shift, 360, 0, "°")}</div>
  <div class="spread"><label for="second">Seconde couleur</label><input id="second" type="color" value="${sc.second}"></div>
  ${range("cal", "Correction de teinte · " + label(k), sc.cal[k] || 0, 60, -60, "°")}
  <div class="line"></div><div class="spread"><h3>Calques</h3>${button("layer", "Plus", "Ajouter", "small")}</div>
  ${
    sc.layers
      .map(
        (
          l,
          i,
        ) => `<div class="stack box"><div class="spread"><div>${esc(l.zones.map(label).join(" · "))}</div>${button("removeLayer:" + i, "Trash2", "Retirer", "sq flat")}</div>
  <div class="row"><input type="color" data-layer="${i}" data-field="a" value="${l.a}"><div class="grow" style="height:12px;border-radius:6px;background:linear-gradient(to right,${l.a},${l.b} ${l.at}%,${l.a})"></div><input type="color" data-layer="${i}" data-field="b" value="${l.b}"></div>${range("at" + i, "Image clé", l.at, 95, 5)}</div>`,
      )
      .join("") ||
    "<small>Sélectionne des zones puis ajoute une transition. Le dernier calque est prioritaire.</small>"
  }
  </section>${perLed(k)}<div class="card pad wrap"><div class="grow">Couleurs récentes</div>${S.recent.map((c) => `<button class="sq" data-act="color:${c}" style="background:${c}" aria-label="${c}"></button>`).join("") || "—"}</div></div>${inspector()}</div>`;
  bindInspector();
  for (let key of ["speed", "shift"]) bindRange(key, (n) => (sc[key] = n), key === "shift" ? "°" : "%");
  bindRange(
    "cal",
    (n) => {
      for (let k of picked()) sc.cal[k] = n;
    },
    "°",
  );
  sc.layers.forEach((l, i) => bindRange("at" + i, (v) => {
    l.at = v;
    sc.pausedLayers = sc.pausedLayers.filter(k => !l.zones.includes(k));
  }, "%", () => l.zones));
  for (const el of $$("[data-pixel], [data-layer], #second")) {
    el.onpointerdown = remember;
    el.oninput = () => {
      if (el.dataset.pixel !== undefined) {
        if (!allow(k)) return;
        sc.pixels[k][+el.dataset.pixel] = el.value.toUpperCase();
        liveScene([k]);
      } else if (el.dataset.layer !== undefined) {
        const layer = sc.layers[+el.dataset.layer];
        layer[el.dataset.field] = el.value;
        sc.pausedLayers = sc.pausedLayers.filter(k => !layer.zones.includes(k));
        updateAnimation();
        liveScene(layer.zones);
      } else {
        sc.second = el.value;
        liveScene();
      }
      paint();
    };
    if (el.dataset.layer !== undefined) el.onchange = () => render();
  }
}
function stopAmbient() {
  if (ambient) clearTimeout(ambient.timer);
  ambient = null;
}
function startAmbient(m) {
  stopAmbient();
  dialog(
    m === "audio" ? "Utiliser le niveau sonore ?" : "Utiliser la couleur des bords ?",
    `<p>${m === "audio" ? "Chroma lit la crête de la sortie audio multimédia, sans microphone." : "Chroma calcule la couleur moyenne du bord de l’écran principal. Un contenu confidentiel peut influencer la couleur."} Aucun enregistrement. L’accès s’arrête quand la fenêtre est masquée ou lorsque tu coupes la source.</p>`,
    "Activer",
    () => {
      const task = (ambient = { mode: m, level: 0 });
      async function poll() {
        if (ambient !== task) return;
        if (!zones.some((k) => (scene().modes[k] || scene().mode) === m)) {
          stopAmbient();
          return;
        }
        try {
          const data = await call("ambient." + m, { confirm: true });
          if (ambient !== task) return;
          Object.assign(task, data);
          task.timer = setTimeout(poll, 155);
        } catch (e) {
          stopAmbient();
          notify(e.message);
        }
      }
      poll();
      render();
    },
  );
}
function stopStream() {
  if (stream) clearTimeout(stream.timer);
  stream = null;
  previewStatus();
}
function toggleStream() {
  if (stream) {
    stopStream();
    render();
    return;
  }
  const keys = picked().filter((k) => ["monitor", "board"].includes(k));
  if (!lightAccess) return;
  if (!aura.active || !keys.length) {
    notify("Active le service Aura dans Paramètres et sélectionne une zone ASUS.");
    return;
  }
  dialog(
    "Diffuser la scène sur ASUS ?",
    `<p>${esc(keys.map(label).join(", "))}. Jusqu’à cinq envois par seconde via Aura. Les autres contrôleurs restent indépendants. La diffusion s’arrête avec cette fenêtre et laisse la dernière couleur envoyée.</p>`,
    "Diffuser",
    () => {
      let lastFrame = "";
      const task = (stream = { keys });
      async function frame() {
        if (stream !== task) return;
        const c = current(keys),
          key = JSON.stringify(c);
        try {
          if (key !== lastFrame) {
            const response = await call("aura.apply", { confirm: true, colors: c });
            const failed = zoneResults(c, response?.results).find(r => !r.ok);
            if (!response?.ok || failed) throw Error(failed?.message || "Échec Aura");
            lastFrame = key;
          }
          if (stream === task) task.timer = setTimeout(frame, 200);
        } catch (e) {
          stopStream();
          notify(e.message);
          render();
        }
      }
      frame();
      render();
    },
  );
}
function formName(title, initial, cb, extra = "") {
  dialog(
    title,
    `<input id="name" autofocus required maxlength="45" value="${esc(initial)}" placeholder="Nom">${extra}`,
    "Enregistrer",
    async () => {
      const name = $("#name").value.trim();
      if (!name) throw Error("Indique un nom.");
      await cb(name);
      await save();
      render();
    },
  );
}
function saveAs() {
  formName(
    "Enregistrer un profil",
    profileNamed(S.active) ? "" : S.active,
    (name) => {
      if (profileNamed(name)) throw Error("Ce nom est déjà utilisé. Choisis un nouveau nom.");
      const p = { name, scene: clone(scene()) };
      if ($("#saveCooling")?.checked) p.cooling = clone(S.cooling);
      S.profiles.push(p);
      S.active = name;
    },
    (S.cooling ? check("saveCooling", "Inclure mes courbes en aperçu") : "") +
      "<small>Le profil reste local. L’enregistrement ne modifie aucun appareil.</small>",
  );
}
function rgbDialog() {
  const c = raw(target());
  dialog(
    "Ajuster la couleur",
    `<select id="format"><option>RVB</option><option>TSV</option></select><div id="channels" class="grid3"></div><div class="box" style="background:${c};height:50px" id="preview"></div>`,
    null,
  );
  function read() {
    let numbers = $$("#channels input").map((i) => clamp(+i.value, 0, +i.max));
    return hex(
      $("#format").value === "RVB" ? numbers : hsv(numbers[0], numbers[1] / 100, numbers[2] / 100),
    );
  }
  function draw() {
    let r = $("#format").value === "RVB";
    const c = raw(target()), [h,s,v] = toHSV(c);
    $("#channels").innerHTML = (r ? rgb(c) : [h, s * 100, v * 100])
      .map(
        (n, i) =>
          `<label class="stack">${(r ? ["Rouge", "Vert", "Bleu"] : ["Teinte", "Saturation", "Valeur"])[i]}<input required type="number" min="0" max="${r ? 255 : i ? 100 : 360}" value="${Math.round(n)}"></label>`,
      )
      .join("");
  }
  draw();
  $("#format").onchange = draw;
  let edited = false;
  $("#channels").oninput = () => {
    if ($$("#channels input").some(el => !el.validity.valid)) return;
    if (!edited) remember();
    edited = true;
    $("#preview").style.background = read();
    setColor(read());
    recent();
  };
}
function zoneState(k) {
  if (["mouse", "keyboard", "dock"].includes(k))
    return razer.lights?.[k]?.ready ? "USB direct" : razer.lights?.[k]?.message || razer.message || "Détection USB…";
  if (aura.active && ["board", "monitor"].includes(k)) return "Service ASUS Aura";
  const d = status.devices.find((d) => d.zones.includes(k));
  return d?.ready ? "USB direct" : d?.message || "Actualiser la détection";
}
function report(res) {
  last = res;
  dialog(
    "Résultat par zone",
    `<div class="stack">${res.map((r) => `<div class="box"><div class="row">${swatch(r.color)}<b>${esc(label(r.zone))}</b><span class="grow"></span><small class="${r.ok ? "good" : "warn"}">${r.verified ? "Relue" : r.ok ? "Envoyée" : r.status === "blocked" ? "Bloquée" : "À vérifier"}</small></div><p class="sm muted">${esc(r.message)}</p></div>`).join("")}</div>`,
    null,
  );
}
async function transmit(colors, test = false, restore = {}, dark = muted) {
  if (!lightAccess) throw Error("Active les envois lumineux avant de transmettre la scène.");
  if (!rearEnabled && Object.hasOwn(colors,"monitor")) throw Error("Le dos de l’écran est exclu des envois.");
  if (busy || liveBusy() || settling()) throw Error("Envoi en cours");
  const targets = Object.keys(colors).map(k => [k, zoneGeneration.get(k)]);
  const checkTargets = () => {
    if (targets.some(([k, generation]) => !zones.includes(k) || zoneGeneration.get(k) !== generation))
      throw Error("Les appareils ont changé. Vérifie la sélection et les couleurs avant de réessayer.");
  };
  checkTargets();
  busy = true;
  stopStream();
  let results = [];
  try {
    const direct = { ...colors },
      via = {},
      pixels = {};
    for (const [k, list] of Object.entries(scene().pixels || {})) {
      if (!colors[k] || dark) continue;
      if (test) throw Error("Uniformise la zone avant un test avec une couleur de retour unique.");
      if (aura.active && k !== "ring")
        throw Error("La personnalisation LED par LED nécessite l’accès direct.");
      if (k==="board"&&S.outputMethod==="fixed") throw Error("Le mode carte seule exclut le ruban ARGB. Choisis Direct dans les paramètres.");
      if (k === "board" && S.boardLeds !== list.length)
        throw Error("Vérifie le nombre de LED dans Paramètres.");
      const scale = (scene().master * (scene().levels[k] ?? 100)) / 10000;
      pixels[k] = list.map((c) => hex(rgb(c).map((n) => n * scale)));
    }
    for (let k of ["monitor", "board"])
      if (aura.active && direct[k]) {
        via[k] = direct[k];
        delete direct[k];
      }
    if (test && Object.keys(via).length)
      throw Error(
        "Le service Aura ne garantit pas la restitution. Quitte sa session avant un test temporisé.",
      );
    if (Object.hasOwn(colors, "board")) cancelBoardProfile();
    if (Object.keys(via).length) {
      let r = await call("aura.apply", { colors: via, confirm: true });
      checkTargets();
      results.push(...zoneResults(via, r.results));
    }
    if (Object.keys(direct).length) {
      const r = await call(test ? "rgb.test" : "rgb.apply", {
        colors: direct,
        pixels,
        confirm: true,
        known: test,
        restore,
        ...directOptions(!!direct.board, pixels.board && S.outputMethod==="static" ? "auto" : S.outputMethod),
      });
      checkTargets();
      const confirmed = zoneResults(direct, r.results);
      results.push(...confirmed);
      if (!test && directSession.active && direct.board)
        towerSent = confirmed.some(r => r.zone === "board" && r.ok && r.status === "sent");
      const count = confirmed.find((r) => r.zone === "monitor" && r.ok)?.ledCount;
      if (Number.isInteger(count) && count > 0 && count <= 20) monitorLeds = count;
      if (test) {
        const returning = Object.fromEntries(confirmed.filter(r => r.ok)
          .map(({zone}) => [zone, restore[zone]]));
        results.push(...zoneResults(returning, r.restore?.results)
          .map(x => ({ ...x, message: "Retour · " + x.message })));
      }
    }
    last = results;
    return results;
  } finally {
    busy = false;
  }
}
function testScene() {
  const keys = picked();
  if (!keys.length) return notify("Sélection verrouillée.");
  const colors = current(keys);
  const lines = keys.map(k => {
    const r = razer.lastRead?.find(x => x.zone === k);
    const old = r?.effect === "Static" && r.ready && r.brightness === 100 && r.rgb?.length === 3 ? hex(r.rgb) : "";
    return `<div class="target-line"><div class="row">${swatch(colors[k])}<b class="grow break">${esc(label(k))}</b><code>${colors[k]}</code></div>
      <div class="sm muted">${esc(zoneState(k))}</div><input required aria-label="Retour · ${esc(label(k))}" placeholder="Retour #RRGGBB" id="back-${k}" value="${old}" pattern="#[a-fA-F0-9]{6}"></div>`;
  }).join("");
  dialog("Tester pendant 10 secondes",
    `<p>Vérifie les couleurs de retour. La restauration dépend de la connexion.</p>
    ${lines}${check("known","Je confirme les couleurs de retour")}`,
    "Démarrer le test", async () => {
      if (!$("#known").checked) throw Error("Vérifie les couleurs de retour.");
      const restore = Object.fromEntries(keys.map(k => [k, $("#back-" + k).value]));
      $("#modalError").textContent = "Test et restauration en cours…";
      report(await transmit(colors, true, restore));
      return false;
    });
}
let imageUndo = null;
function display() {
  if (!hasDisplay()) {
    const screens = (inv.displays || []).map(d => `<div class="box">${esc(d.model)}</div>`).join("");
    main.innerHTML = `<section class="pad stack"><div class="spread"><h2>Écrans identifiés</h2>${button("refresh", "RefreshCw", "Actualiser")}</div>
      ${screens || "<p>Aucun écran identifié.</p>"}<small>Aucun réglage d’écran compatible sur cette configuration.</small></section>`;
    return;
  }
  const data = imageState;
  main.innerHTML = `<div class="grid2"><section class="stack">
 <div class="pad stack"><div class="row">${ic("Monitor", 24)}<h2>ASUS PG32UCDMR</h2></div>
 <div class="monitor-figure"><svg viewBox="-16 -8 384 280" role="img" aria-label="1. Logo en façade. 2. Projection du pied, vue de face.">${monitorFront(true)}</svg></div>
 <small>Vue de face · Les repères montrent les emplacements. L’éclairage réel peut être différent.</small></div>
 <section class="pad stack"><h3>1 · Logo en façade</h3>
 <div id="frontPanel" class="stack">${frontPanel()}</div>
 <div class="row sm">${swatch("#fc393c")} Rouge en marche ${swatch("#ff9017")} Orange en veille</div>
 <small>Le voyant indique l’état de l’écran. ASUS propose marche ou arrêt. Avec le joystick, ouvre Config système → Indicateur d’alimentation.</small></section>
 <details class="pad"><summary>Dos de l’écran · ${rearEnabled?"disponible":"exclu"}</summary>
 <div class="stack"><p>Les trois LED Aura pilotent l’arrière. Chroma les exclut des scènes et des raccourcis à chaque ouverture.</p>
 ${check("rearOpt","Inclure le dos dans les zones RVB pour cette session",rearEnabled)}
 ${rearEnabled?button("quickLight:monitor","Palette","Changer le dos uniquement","small"):""}</div></details></section>
 <div class="stack">
 <section class="pad stack"><h3>2 · Projection sous le pied</h3>
 <p>Ouvre le menu sur l’écran, puis va dans <b>Effet éclairage → Lumière en mouvement</b>.</p>
 <div class="osdlevels"><span>Arrêt</span><span>Niveau 1</span><span>Niveau 2</span><span>Niveau 3</span></div>
 <small>ASUS propose trois intensités et l’arrêt. La couleur de la projection ne se choisit pas dans le menu.</small>
 <div class="menu-remote">
 <div class="stack">${button("osdKey:open","Monitor","Ouvrir le menu","primary small")}${button("osdKey:back","Undo2","Retour","small")}${button("osdKey:close","X","Fermer le menu","small")}</div>
 <div class="remote-keys" aria-label="Télécommande du menu de l’écran">
 ${[["up","↑","Haut"],["left","←","Gauche"],["enter","OK","Valider"],["right","→","Droite"],["down","↓","Bas"]].map(([key,text,title])=>`<button type="button" class="key-${key}" data-act="osdKey:${key}" aria-label="${title}" title="${title}">${text}</button>`).join("")}</div></div>
 <small id="osdFeedback" role="status">Une touche déplace le menu physique. Vérifie la ligne sélectionnée sur le moniteur avant de valider avec OK. Si le menu ne répond pas, utilise le joystick.</small></section>
 <div class="pad stack"><div class="spread"><h2>Image affichée</h2>${button("ddc", "RefreshCw", data ? "Relire" : "Lire les réglages", "small")}</div>
 <p class="muted">${esc(data?.message || "Interroge l’écran par DDC/CI pour afficher ses réglages disponibles. Cette lecture ne change pas l’image.")}</p>
 ${(data?.controls || [])
   .map(
     (
       c,
     ) => `<div class="line"></div><div class="spread"><div>${esc(c.label)}</div>${c.options.length ? `<select id="ddc-${c.id}" ${c.writable ? "" : "disabled"}>${choices(Object.fromEntries(c.options.map((o) => [o.value, o.label])), c.value)}</select>` : `<b id="v-${c.id}">${c.value}</b>`}</div>
 <div class="row">${c.options.length ? "" : `<input type="range" id="ddc-${c.id}" aria-label="${esc(c.label)}" min="${c.min}" max="${c.max}" value="${c.value}" ${c.writable ? "" : "disabled"}>`}${c.writable ? button("vcp:" + c.id, "Check", "Régler", "small") : ""}</div>`,
   )
   .join("")}
 ${imageUndo ? button("vcpUndo", "Undo2", "Rétablir " + imageUndo.label + " (" + imageUndo.value + ")") : ""}
 <small>Les réglages d’image restent indépendants des profils LED. Chroma conserve le HDR, le profil ICC, la fréquence et les protections OLED.</small></div>
 <div class="pad stack"><h3>Écrans identifiés</h3>${(inv.displays || []).map((d) => `<div class="spread">${esc(d.model)} <small>${d.model === "PG32UCDMR" ? "Cible DDC/CI" : "Hors sélection"}</small></div>`).join("")}</div></div></div>`;
  $("#rearOpt").onchange = async (e) => {
    stopStream();
    rulePermit = false;
    rearEnabled = e.target.checked;
    await refresh();
    render();
  };
  for (const c of data?.controls || [])
    if (!c.options.length)
      $("#ddc-" + c.id).oninput = (e) => ($("#v-" + c.id).textContent = e.target.value);
}
let imported = null,
  ruleOriginal = null,
  rulePermit = false,
  paused = false;
function profileCard(p, i) {
  const c = (zones.length ? zones : Object.keys(names)).map((k) => p.scene.colors[k]).filter(valid);
  const colors = [...new Set(c)];
  const gradient = colors.length > 1 ? `linear-gradient(110deg,${colors.join(",")})` : colors[0] || "var(--card)";
  return `<article class="pad stack profile${S.active === p.name ? " current" : ""}">
 <div class="sample" style="--spectrum:${gradient}" aria-hidden="true">
   <svg viewBox="0 0 300 80" preserveAspectRatio="none">${Array.from({ length: 16 }, (_, j) =>
    `<path d="M-5 ${17 + 5*j} C84 ${120 - j*5},174 ${-84 + j*7},306 ${29 + j*4}"/>`).join("")}</svg>
   <div>${colors.map(swatch).join("")}</div>
 </div>
 <div class="spread"><h3 class="break">${esc(p.name)}</h3>${S.active === p.name ? ic("CircleCheck") : ""}</div>
 <small>${p.builtin ? "Modèle" : p.from ? esc(p.from) : "Profil local"}${p.cooling ? " · courbes incluses" : ""}</small>
 <div class="wrap">${button("choose:" + i, "Eye", "Aperçu", "small")}${button("use:" + i, "Check", "Activer", "small")}${p.builtin ? "" : button("delete:" + i, "Trash2", "Supprimer", "sq flat")}</div></article>`;
}
function profilesPage() {
  main.innerHTML = `<div class="stack"><div class="wrap">${button("save", "Plus", "Enregistrer sous…", "primary")}${button("import", "Upload", "Importer")}${button("export", "Download", "Exporter")}${button("nav:migration", "Import", "Depuis CAM / ASUS")}</div>
 <div class="grid3">${profiles().map(profileCard).join("")}</div>
 <div class="pad stack"><div class="spread"><h2>Règles automatiques</h2>${button("rule", "Plus", "Créer une règle", "small")}</div>
 <p class="muted">Première règle applicable en priorité. Quand elle se termine, la scène précédente revient. Les courbes et l’image restent inchangées.</p>
 <div class="wrap">${button("pause", paused ? "Play" : "Pause", paused ? "Reprendre" : "Suspendre", "small")}
 ${button("arm", rulePermit ? "LockOpen" : "Lock", rulePermit ? "Désactiver les envois" : "Autoriser les envois…", "small")}<span id="ruleState" class="muted sm">${ruleLive ? "Active · " + esc(ruleLive.name) : "En attente"}</span></div>
 ${S.rules.map((r, i) => `<div class="box row"><b>${i + 1}</b><div class="grow break">${esc(r.exe || r.start + " – " + r.end)} → ${esc(r.name)}</div>${i ? button("up:" + i, "ChevronLeft", "Prioritaire", "small") : ""}${button("delRule:" + i, "Trash2", "Supprimer", "sq flat")}</div>`).join("") || "<small>Aucune règle créée.</small>"}
 </div></div>`;
}
function createRule() {
  dialog(
    "Nouvelle règle",
    `<label class="stack">Profil<select id="ruleName">${profiles()
      .map((p) => `<option>${esc(p.name)}</option>`)
      .join("")}</select></label>
 <label class="stack">Programme (facultatif)<input id="exe" placeholder="jeu.exe" maxlength="130"></label><small>Indique uniquement le nom du fichier. Sinon, définis la plage horaire.</small>
 <div class="grid2"><label class="stack">Début<input type="time" value="21:00" id="start" required></label><label class="stack">Fin<input id="end" type="time" value="07:00" required></label></div>`,
    "Créer",
    async () => {
      const exe = $("#exe").value.trim();
      if (exe && !/^[^\\/:*?"<>|]+\.exe$/i.test(exe))
        throw Error("Exécutable attendu, par exemple jeu.exe");
      S.rules.push({ name: $("#ruleName").value, exe, start: $("#start").value, end: $("#end").value });
      await save();
      render();
    },
  );
}
let rulesBusy = false;
async function rules() {
  if (
    !ready ||
    rulesBusy ||
    busy || liveBusy() || settling() ||
    dlg.open ||
    window.coolingBusy?.() ||
    (!S.rules.length && !ruleLive)
  )
    return;
  rulesBusy = true;
  try {
    const names = paused ? [] : [...new Set(S.rules.map(r => r.exe).filter(Boolean))];
    const active = names.length ? await call("rules.active", { names }) : [];
    let d = new Date(),
      time = ("0" + d.getHours()).slice(-2) + ":" + ("0" + d.getMinutes()).slice(-2);
    const match = paused
      ? null
      : S.rules.find((r) =>
          r.exe
            ? active.includes(r.exe)
            : r.end > r.start
              ? time >= r.start && time < r.end
              : time >= r.start || time < r.end,
        );
    if ((match || null) === ruleLive) return;
    if (match) {
      if (!ruleOriginal) ruleOriginal = { name: S.active, scene: clone(scene()) };
      choose(match.name);
    } else if (ruleOriginal) {
      cancelBoardProfile();
      S.active = ruleOriginal.name;
      S.scene = ruleOriginal.scene;
      ruleOriginal = null;
    }
    ruleLive = match || null;
    render();
    if (rulePermit) {
      const result = await transmit(current(zones));
      if (!result.every((r) => r.ok)) {
        rulePermit = false;
        notify("Envoi incomplet. Consulte Diagnostic. Automatisation repassée en aperçu.");
      }
    }
  } catch (e) {
    rulePermit = false;
    notify(e.message);
  } finally {
    rulesBusy = false;
  }
}
function exportProfiles() {
  const list = clone(S.profiles);
  // Loading settings can change object key order. Preserve the order of curve points.
  const key = value => JSON.stringify(value, (_, v) =>
    v && typeof v === "object" && !Array.isArray(v)
      ? Object.fromEntries(Object.keys(v).sort().map(k => [k, v[k]]))
      : v);
  const current = key(scene()), curves = key(S.cooling);
  if (!list.some(p => key(p.scene) === current && (!S.cooling || key(p.cooling) === curves))) {
    if (list.length >= 128)
      throw Error("Export impossible. La scène courante et ses courbes dépasseraient la limite de 128 profils.");
    let name = "Scène courante";
    for (let n = 2; profileNamed(name); n++) name = "Scène courante " + n;
    const snapshot = {name, scene: clone(scene())};
    if (S.cooling) snapshot.cooling = clone(S.cooling);
    list.push(snapshot);
  }
  return {version: 1, profiles: list};
}
function previewImport(arr, from) {
  const unique = arr.filter(
    (p, i) =>
      p.name &&
      !profileNamed(p.name) &&
      arr.findIndex((t) => t.name.toLowerCase() === p.name.toLowerCase()) === i,
  );
  if (!unique.length) {
    notify("Aucun nouveau profil à importer.");
    return;
  }
  dialog(
    "Comparer avant import",
    `<p>${esc(from)} · ${unique.length} nouveau(x) profil(s). Les profils existants gardent leurs réglages. Vérifie la correspondance des zones avant toute application.</p>
 ${unique
   .map(
     (p) =>
       `<div class="box stack"><b class="break">${esc(p.name)}</b>${
         zones
           .filter((k) => p.scene.colors[k] !== raw(k))
           .map(
             (k) =>
               `<div class="spread"><span>${esc(label(k))}</span><div class="row">${swatch(raw(k))} → ${swatch(p.scene.colors[k])}<code>${p.scene.colors[k]}</code></div></div>`,
           )
           .join("") || "<small>Mêmes couleurs de base</small>"
       }</div>`,
   )
   .join("")}
 <small>${arr.length - unique.length} doublon(s) ignoré(s). Les zones absentes restent enregistrées.</small>`,
    "Importer localement",
    async () => {
      if (unique.length + S.profiles.length > 128) throw Error("Maximum 128 profils.");
      S.profiles.push(...unique);
      try {
        await save();
      } catch (e) {
        S.profiles.splice(-unique.length);
        throw e;
      }
      imported = unique;
      notify("Import terminé. Annulation disponible dans Migration.");
      render();
    },
  );
}
function camProfiles() {
  return (inv.cam?.profiles || [])
    .filter((p) => valid(p.logo) || valid(p.ring))
    .map((p) => {
      const sc = clone(scene());
      delete sc.pixels.ring;
      sc.layers = sc.layers
        .map((l) => ({ ...l, zones: l.zones.filter((k) => k !== "ring" && k !== "logo") }))
        .filter((l) => l.zones.length);
      for (const k of ["logo", "ring"])
        if (valid(p[k])) {
          sc.colors[k] = p[k];
          sc.modes[k] = "fixed";
          sc.levels[k] = Math.round(100 * (p.zones?.[k]?.brightness ?? 1));
        }
      return { name: "CAM · " + (p.name || "Défaut"), scene: sc, from: "NZXT CAM", sourceColors: p.colors };
    });
}
function asusProfiles() {
  let out = [];
  for (const a of inv.asus?.aura?.scenes || []) {
    if (!a.enabled || !["S0", "On"].includes(a.state)) continue;
    const sc = clone(scene()),
      l = a.leds.find((x) => x.zone === "Mainboard_Master");
    if (!l || a.mode !== 1 || !Number.isFinite(l.raw) || !Number.isFinite(l.lightness)) continue;
    const max = l.lightness + l.saturation * Math.min(l.lightness, 1 - l.lightness);
    sc.colors.board = hex(hsv(l.hue, max ? 2 - (2 * l.lightness) / max : 0, max));
    sc.modes.board = "fixed";
    out.push({ name: "Aura · " + a.device, from: "ASUS · aperçu du réglage maître", scene: sc });
  }
  return out;
}
function migrationAccess(v) {
  const info = v.cooling_control?.check?.asus;
  const status = window.boardCoolingStatus?.(v, info);
  const board = status ? [status.reading, status.method + ".", status.probe, status.zero].filter(Boolean).join(" ")
    : "Mesures et commande de la carte mère à vérifier.";
  const measured = v.kraken_online === true && [v.liquid_temp, v.pump_rpm, v.fan_rpm].every(Number.isFinite);
  const kraken = measured ? "Liquide et vitesses lus par USB." +
    (v.kraken_cam_active === true ? " NZXT CAM actif, lecture seule." : " Commande des courbes à vérifier séparément.")
    : "Mesures USB du Kraken à vérifier.";
  return {board, kraken};
}
function refreshMigration() {
  const status = migrationAccess(sample);
  for (const [id, text] of Object.entries(status)) {
    const node = $("#migration-" + id);
    if (node && node.textContent !== text) node.textContent = text;
  }
}
function migration() {
  const c = inv.cam || {},
    a = inv.asus || {},
    cc = c.cooling || {};
  const cam = inv.conflicts.find((k) => k.id === "cam"),
    asus = inv.conflicts.find((k) => k.id === "armoury");
  const showCam = cam?.installed || c.available || zones.includes("ring");
  const board = zones.includes("board") || /^ROG STRIX B550-F GAMING$/i.test(inv.board?.trim() || "");
  const showAsus = asus?.installed || a.aura?.scenes?.length || board || hasDisplay();
  const access = migrationAccess(sample);
  main.innerHTML = `<div class="stack"><div class="spread"><h2>Gestionnaires et profils</h2>${button("refresh", "RefreshCw", "Actualiser", "small")}</div>
 ${managersPanel()}<div class="grid2">${showCam ? `<article class="pad stack"><h2>NZXT CAM <small>${esc(cam?.version)}</small></h2>
 <p class="box sm" id="migration-kraken">${esc(access.kraken)}</p>
 <p>Chroma peut lire le Kraken X2 et programmer ses deux courbes sur liquide par USB sans NZXT CAM. La programmation exige le firmware 6.2 et l’accès exclusif. La persistance après une coupure de courant et la récupération des profils CAM ne sont pas garanties.</p>
 <div class="line"></div><h3>${esc(c.name || "Aucun profil CAM")}</h3>
 ${["logo", "ring", "all"].map((k) => `<div class="spread">${k === "all" ? "Entrée globale" : names[k]}<span class="row mono">${swatch(c[k])}${esc(c[k] || "—")}</span></div>`).join("")}
 <p class="muted sm">Les zones distinctes priment dans l’aperçu. La valeur globale reste conservée à part. La priorité sur le matériel reste à confirmer.</p>
 ${["pump", "fan"].map((k) => `<div class="spread"><b>${k === "pump" ? "Pompe" : "Radiateur"}</b><small>${esc(cc[k]?.mode || "—")} · ${esc(cc[k]?.source === "Liquid" ? "Liquide" : cc[k]?.source || "—")}</small></div>`).join("")}
 ${button("cam", "Import", "Importer les couleurs fixes (" + camProfiles().length + ")") + button("nav:cooling", "Fan", "Voir les courbes")}
 </article>` : ""}${showAsus ? `<article class="pad stack"><h2>Armoury Crate <small>${esc(asus?.version)}</small></h2>
 ${board ? `<p class="box sm" id="migration-board">${esc(access.board)}</p>
 <p>Si le service de ventilation ASUS contrôle les prises, Chroma évite les écritures ACPI concurrentes.</p>
 ${button("nav:cooling", "Fan", "Voir les prises et les sondes")}` : ""}
 <p>Le mode Aura utilise le service d’éclairage ASUS. Les appareils compatibles disposent aussi du pilotage USB direct.</p>
 <div class="line"></div><h3>Réglages récupérables</h3>
 ${(a.scenarios || []).map((r) => `<div class="spread">${esc(r.name)}<small>${esc(r.mode)}</small></div>`).join("")}
 ${(a.aura?.scenes || []).map((r) => `<div class="box"><b>${esc(r.device)} · ${esc(r.state)}</b><p class="muted sm">${r.enabled ? "Activé" : "Inactif"} · ${r.leds.length} entrées LED</p></div>`).join("") || "<small>Aucun profil Aura reconnu.</small>"}
 ${button("asus", "Import", "Comparer les couleurs Aura (" + asusProfiles().length + ")") + button("nav:settings", "Settings", "Accès aux appareils ASUS")}
 </article>` : ""}</div>
 <div class="pad stack"><h3>Retour aux réglages d’origine</h3><p>Avant de reprendre les effets d’un autre logiciel, arrête les diffusions puis quitte RustCore Chroma. Les imports laissent les fichiers constructeurs intacts.</p>${imported ? button("rollback", "Undo2", "Annuler le dernier import") : ""}</div></div>`;
}
function diagnostic() {
  main.innerHTML = `<div class="stack"><div class="pad stack"><div class="spread"><h2>Configuration actuelle</h2>${button("refresh", "RefreshCw", "Actualiser")}</div>
 <div class="grid3">${[inv.cpu, inv.gpu, inv.board].map((c) => `<div class="box">${esc(c)}</div>`).join("")}</div><small>${esc(inv.os)} · ${esc(inv.ram_gb)} Gio de mémoire</small>
 ${(inv.warnings || []).map((w) => `<small class="warn">${esc(w)}</small>`).join("")}</div>
 <div class="card entries"><div class="spread"><h2>Appareils</h2>${button("razer", "Battery", "Relire les appareils Razer", "small")}</div>${inv.devices.map((d) => `<div class="row">${ic(icons[d.id] || "Plug")}<div class="grow"><b>${esc(d.name)}</b><p class="sm muted">${esc(d.detail)}</p><p class="sm accent">${d.zones.length ? esc(zoneState(d.zones[0])) : "Aucune zone RGB établie"}</p></div><code>${esc(d.usb || "—")}</code></div>`).join("")}</div>
 ${managersPanel()}
 <div class="pad stack"><div class="spread"><h2>Stockage et mémoire</h2>${button("usage", "HardDrive", "Mesurer", "small")}</div><div class="grid2" id="usage"><small>Capacité disponible et processus les plus gourmands en mémoire.</small></div></div>
 <details class="pad"><summary>Versions installées</summary>${Object.entries(inv.versions || {})
   .map(([k, v]) => `<div class="spread">${esc(k)}<code>${esc(v)}</code></div>`)
   .join("")}</details>
 ${last.length ? button("report", "ClipboardList", "Dernier envoi") : ""}</div>`;
}
let appVersion = "", openingUpdate = false, startupAvailable = true;
let asusSetup = null, checkingSetup = false, installingSetup = false, setupDismissed = false;
function setupVisible() {
  return ready && lightAccess && !hidden && !mini && !document.hidden && !window.chromaSmoke && !window.benchmark;
}
function setupSession() {
  return aura.active || directSession.active || camSession.active || sample.kraken_watching ||
    towerAccess === "asking" || [directSession, camSession].some(s =>
      ["starting", "restoring", "keeping"].includes(s.phase));
}
function setupBusy() {
  return closing || openingUpdate || busy || moving || liveBusy() || settling() || liveSaveTimer ||
    osdBusy || stream || ambient || rulesBusy || rulePermit || pendingSaves || rpc.size ||
    dlg.open || $("dialog[open]") || setupSession();
}
function setupEligible() {
  return asusSetup?.eligible === true && asusSetup.available === true &&
    asusSetup.installed === false && asusSetup.busy === false &&
    !automaticTower(directSession);
}
function offerSetup() {
  return setupVisible() && setupEligible() && !setupDismissed && S.deferAsusSetup !== true &&
    page !== "settings" && !checkingSetup && !installingSetup && !setupBusy();
}
function setupContent(settings) {
  if (installingSetup) return '<span class="sm" role="status">Installation de l’accès ASUS en cours…</span>';
  if (!setupEligible() || setupSession()) {
    if (settings && asusSetup?.message && !asusSetup.installed && directSession.access === "windows")
      return `<small>${esc(asusSetup.message)}</small>`;
    return "";
  }
  const version = asusSetup.version ? " · " + esc(asusSetup.version) : "";
  return `<div class="grow">${settings ? "" : "<strong>Évite les demandes Windows à chaque session</strong>"}
    <small>Un seul accord Windows pour l’éclairage de la tour uniquement. MSI local non signé${version}.</small></div>
    <div class="row">${button("installAsus", "Plug", "Installer l’accès ASUS", "small primary")}
    ${settings ? "" : button("deferAsus", null, "Plus tard", "small flat")}</div>`;
}
function paintSetup() {
  // This strip is a sibling of the scrollable editor. Never rebuild a page or
  // replace a live input to display a newly available installation.
  let strip = $("#asusOffer");
  if (!strip && offerSetup() && main) {
    main.insertAdjacentHTML("beforebegin", '<section id="asusOffer" aria-label="Accès à l’éclairage ASUS"></section>');
    strip = $("#asusOffer");
  }
  const visible = setupVisible() && page !== "settings" && !dlg.open && !$("dialog[open]") &&
    !openingUpdate && !closing && !setupSession() && (installingSetup ||
      (setupEligible() && !setupDismissed && S.deferAsusSetup !== true));
  if (strip && !visible) {
    strip.remove();
    strip = null;
  }
  for (const slot of [strip, $("#asusSetupSettings")]) {
    if (!slot) continue;
    const html = setupContent(slot !== strip);
    if (slot.dataset.content !== html) {
      slot.innerHTML = html;
      slot.dataset.content = html;
    }
    const install = slot.querySelector('[data-act="installAsus"]');
    if (install) install.disabled = !!(checkingSetup || setupBusy());
  }
}
async function checkSetup(force = false) {
  if (!setupVisible() || checkingSetup || installingSetup || closing) return;
  if (asusSetup && !force) return paintSetup();
  checkingSetup = true;
  try {
    asusSetup = await call("aura_setup.status");
  } catch (error) {
    asusSetup = {message: error.message || "Accès ASUS indisponible."};
  } finally {
    checkingSetup = false;
    paintSetup();
  }
}
async function deferSetup() {
  S.deferAsusSetup = true;
  paintSetup();
  await save();
}
async function installSetup() {
  if (installingSetup || checkingSetup || !setupVisible() || !setupEligible()) return;
  if (page !== "settings" && (S.deferAsusSetup === true || setupDismissed)) return;
  if (setupBusy()) return notify("Termine l’opération ou la session en cours avant d’installer l’accès ASUS.");
  installingSetup = true;
  paintSetup();
  try {
    // Recheck on the explicit request. An in-flight query must not outlive
    // a hide, a new USB operation or a change of Windows service ownership.
    asusSetup = await call("aura_setup.status");
    if (!setupVisible() || setupBusy()) return;
    if (!setupEligible()) return notify(asusSetup.message || "L’installation ASUS n’est plus nécessaire.");
    const result = await call("aura_setup.install", {confirm:true})
      .catch(error => ({ok:false, message:error.message}));
    setupDismissed = true;
    const [status, session] = await Promise.all([
      call("aura_setup.status").catch(() => null),
      call("direct.status").catch(() => null),
    ]);
    asusSetup = status;
    if (session) directSession = session;
    if (result.cancelled) await deferSetup();
    if (result.ok && result.installed && status?.installed && session?.access === "relay" && session.ok !== false) {
      if (towerAccess === "paused") towerAccess = "idle";
      notify("Accès ASUS installé. Tu peux modifier l’éclairage de la tour.");
    } else if (result.ok) {
      notify("Installation terminée. L’accès ASUS n’a pas pu être confirmé.");
    } else {
      notify(result.message || (result.cancelled ? "Installation annulée." : "Échec de l’installation ASUS."));
    }
  } finally {
    installingSetup = false;
    if ($("#asusPanel")) $("#asusPanel").innerHTML = asusControls();
    paintSetup();
  }
}
window.requestClose = (quitFromTray = false) => {
  if ((lightAccess || sensorPreview()) && !quitFromTray && !window.trayUnavailable && S.closeToTray === true) return command("hide");
  return action("quit").catch(e => notify(e.message));
};

async function finishLighting() {
  if (closing) return;
  if (installingSetup) return notify("Attends la fin de l’installation ASUS avant de quitter.");
  if (busy || osdBusy || rulesBusy || towerAccess === "asking") return window.busyQuit();
  closing = true;
  try {
    // Let pending USB writes finish. A transient Razer frame is insufficient
    // when the application is closed immediately after picking a colour.
    const deadline = Date.now() + 12000;
    while (liveBusy() || settling() || window.coolingBusy?.()) {
      if (Date.now() >= deadline) return window.busyQuit();
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    if (liveSaveTimer) await save();
    if (pendingSaves) await writes;
    if (busy || osdBusy || rulesBusy) return window.busyQuit();
    cancelBoardProfile();
    if (directSession.active && towerSent && S.keepLights === true && !aura.active) {
      const state = await call("direct.keep", {confirm:true});
      directSession = state;
      if (!state.ok || state.active || state.phase !== "kept")
        throw Error(state.message || "Impossible de conserver l’éclairage de la tour.");
      S.asusHeld = true;
      await save();
    } else if (directSession.active && directSession.access === "relay") {
      // Le superviseur local doit confirmer la restitution avant la sortie.
      const state = await call("direct.stop", {confirm:true});
      directSession = state;
      if (state.phase !== "restored" || !state.ok || state.active)
        throw Error(state.message || "Retour de LightingService non confirmé.");
    }
    command("quit");
  } finally { closing = false; }
}

async function setCloseToTray(enabled) {
  const previous = S.closeToTray;
  S.closeToTray = enabled;
  try {
    await save();
  } catch (error) {
    S.closeToTray = previous;
    throw error;
  }
}

function settingsPage() {
  const board = zones.includes("board");
  const showAsus = board || hasDisplay() || directSession.active || aura.active || S.asusHeld;
  main.innerHTML = `<div class="grid2"><div class="stack">
 ${zones.includes("ring") ? `<section class="pad stack" id="krakenPanel">${krakenPanel()}</section>` : ""}
 <section class="pad stack"><h2>Application</h2><div class="spread">Thème<select id="theme">${choices({ dark: "Sombre", light: "Clair", system: "Windows" }, S.theme || "dark")}</select></div>
 ${check("startup", "Démarrer avec Windows dans la zone de notification", boot)}
 ${!startupAvailable ? "<small>Entrée de démarrage inaccessible ou utilisée par une autre installation.</small>" : ""}
 ${board ? `${check("autoTower", "Préparer la tour à l’ouverture", S.autoTower === true)}
 <small>Si ASUS contrôle la tour, Chroma suspend son service d’éclairage et vérifie la connexion USB. Aucune couleur n’est envoyée.</small>
 ${check("keepLights", "Garder la couleur de la tour en quittant", S.keepLights === true)}
 <small>Après un envoi direct réussi, le service d’éclairage ASUS reste en pause. Les couleurs fixes restent sur les appareils alimentés. Les animations cessent à la fermeture.</small>` : ""}
 ${check("closeToTray", "Fermer dans la zone de notification", S.closeToTray === true)}
 <small>${window.trayUnavailable ? "Icône indisponible. La croix quittera Chroma pour cette session." : "Si la croix masque Chroma, clique sur son icône pour le rouvrir. Un clic droit donne accès à Quitter."}</small>
 ${button("mini", "Minimize2", "Mini-moniteur")}${button("layoutReset", "RotateCcw", "Réinitialiser la disposition")}
 ${button("backup", "Undo2", "Récupérer la sauvegarde précédente…")}
 </section><div class="pad stack"><h3>RustCore Chroma</h3><p class="muted">Version ${esc(appVersion)} · Windows x64<br>Profils et historique sur ce PC. Aucune télémétrie envoyée.</p>${button("update", "Download", "Mettre à jour")}<small>Après confirmation, redémarrage automatique dès que les réglages sont enregistrés et les contrôleurs libres.</small>${button("quit", "Power", "Quitter RustCore Chroma")}</div></div>
 <div class="stack">${showAsus ? `<section class="pad stack" id="asusPanel">${asusControls()}</section>` : managersPanel()}
 ${board ? `<section class="pad stack"><h3>Prise ARGB 5 V</h3>
 <p class="sm muted">Sur la B550-F reconnue, Chroma réactive la sortie des ventilateurs avant d’envoyer la couleur.</p>
 ${zones.includes("board")?button("syncTower","PcCase","Synchroniser en violet","primary"):""}
 <label class="stack">Nombre de LED en accès direct<input id="leds" min="1" max="120" type="number" placeholder="Inconnu" value="${S.boardLeds || ""}"></label>
 <label class="stack">Mode de la tour<select id="boardMethod">${choices(outputMethods,S.outputMethod||"auto")}</select></label>
 <small>Vide en mode direct = 120 positions sur ta B550-F, même si moins de LED sont raccordées. Choisis « Carte et prises 12 V seules » pour exclure la sortie ARGB. Le mode Gen1 change le protocole de la prise.</small>
 ${button("saveLeds", "Save", "Enregistrer le câblage")}</section>` : ""}</div></div>`;
  $("#theme").onchange = (e) => {
    S.theme = e.target.value;
    theme();
    save();
  };
  if (board) for (const key of ["autoTower","keepLights"]) $("#" + key).onchange = async (e) => {
    const previous = S[key];
    S[key] = e.target.checked;
    try { await save(); }
    catch (error) {
      S[key] = previous;
      e.target.checked = previous === true;
      notify(error.message);
    }
  };
  $("#closeToTray").onchange = async (e) => {
    e.target.disabled = true;
    try {
      await setCloseToTray(e.target.checked);
    } finally {
      e.target.checked = S.closeToTray === true;
      e.target.disabled = false;
    }
  };
  $("#startup").disabled = !startupAvailable;
  $("#startup").onchange = async (e) => {
    e.target.disabled = true;
    try {
      boot = (await call("startup", { enabled: e.target.checked })).enabled;
    } finally {
      e.target.checked = boot;
      e.target.disabled = false;
    }
  };
}
function theme() {
  const light = S.theme === "light" || (S.theme === "system" && matchMedia("(prefers-color-scheme:light)").matches);
  document.documentElement.classList.toggle("light", light);
  command("frameTheme", { light });
}
matchMedia("(prefers-color-scheme:light)").addEventListener("change", theme);
const meterKeys = [
  ["cpu_temp", "CPU", "Cpu", "°C"],
  ["gpu_temp", "GPU", "Microchip", "°C"],
  ["liquid_temp", "Liquide", "Droplets", "°C"],
  ["pump_rpm", "Pompe", "Fan", "tr/min"],
];
let fullMeters, miniMeters;
// Four meters share these exact SVG coordinates. Cache at most 32 widths.
const sparkX = [];
function createMeters(compact) {
  // The footer and mini view live outside the page replaced by render().
  const container = compact ? $("#mini") : $("#meters");
  if (compact) {
    container.innerHTML =
      `<div class="spread"><b>RustCore Chroma</b>${button("full", "Maximize2", "Agrandir", "sq flat")}</div><div class="grid2">` +
      meterKeys.map(([, title, icon]) =>
        `<div class="box spread">${ic(icon)} <small>${title}</small><b></b></div>`).join("") + "</div>";
  } else {
    container.innerHTML = meterKeys.map(([k, title, icon]) =>
      `<button data-act="meter:${k}">${ic(icon, 21)}<div><small>${title}</small><strong><span></span><small class="reason"></small></strong></div>` +
      '<svg viewBox="0 0 90 30" class="spark" aria-hidden="true" style="display:none"><polyline fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.7"/></svg></button>').join("");
  }
  return [...container.querySelectorAll(compact ? ".box" : "button")].map(node => ({
    node, value:node.querySelector(compact ? "b" : "strong span"),
    reason:node.querySelector(".reason"), line:node.querySelector("polyline"),
  }));
}
function drawMeters() {
  if (hidden || document.hidden) return;
  const finite = Number.isFinite;
  const meters = mini ? (miniMeters ??= createMeters(true)) : (fullMeters ??= createMeters(false));
  const end = history.length;
  let first = Math.max(0, end - 32);
  // Match the monitor's segment boundaries after sleep or a clock adjustment.
  if (!mini) for (let i = end - 1; i > first; --i) {
    const gap = history[i].timestamp - history[i - 1].timestamp;
    if (gap < 0 || gap > 10000) {
      first = i;
      break;
    }
  }
  for (const [i, [k, title, , unit]] of meterKeys.entries()) {
    const {node, value, reason, line} = meters[i];
    const v = sample[k], hint = sample.reasons?.[k] || title;
    const valid = Number.isFinite(v), text = valid ? Math.round(v) + " " + unit : "—";
    if (node.title !== hint) node.title = hint;
    if (value.textContent !== text) value.textContent = text;
    if (mini) continue;
    const detail = valid ? "" : k === "cpu_temp" && Number.isFinite(sample.cpu_load)
      ? " Charge " + Math.round(sample.cpu_load) + " %" : " Indisponible";
    if (reason.textContent !== detail) reason.textContent = detail;
    // Filtering missing values would join both sides of a disconnection.
    // Draw only the contiguous tail and avoid allocating three arrays per meter.
    let start = end, min = Infinity, max = -Infinity;
    while (start > first) {
      const value = history[start - 1][k];
      if (!finite(value)) break;
      if (value < min) min = value;
      if (value > max) max = value;
      --start;
    }
    const count = end - start;
    const display = count > 1 ? "" : "none";
    if (line.ownerSVGElement.style.display !== display) line.ownerSVGElement.style.display = display;
    if (count < 2) {
      if (line.hasAttribute("points")) line.removeAttribute("points");
      continue;
    }
    const xs = sparkX[count] ??= Array.from({length:count}, (_, j) => (j ? " " : "") + j * 90 / (count - 1) + ",");
    const range = Math.max(3, max - min);
    let points = "";
    for (let j = start; j < end; j++) {
      points += xs[j - start] + (26 - (history[j][k] - min) * 21 / range);
    }
    if (line.getAttribute("points") !== points) line.setAttribute("points", points);
  }
}
function dashboardVisible() {
  return !hidden && !mini && !document.hidden;
}
function resumeDashboard() {
  if (!ready || hidden || document.hidden) return;
  drawMeters();
  if (mini) return;
  paint();
  if (page === "monitor") window.refreshMonitor?.(api);
  if (page === "migration") refreshMigration();
  if (page === "cooling") window.coolingTick?.(sample);
  if (scanDeferred) pollDevices().catch(e => notify(e.message));
}
window.onSample = (v) => {
  sample = v;
  discoverRazer(v.razer_hid).catch(() => {});
  updateKrakenPanel(v);
  if (v.boardRefreshError) boardRefreshFailed(v);
  if (v.asus_session) updateAsusPanel(v.asus_session);
  // Only numeric readings (including the timestamp) feed charts and CSV.
  // Keep the full diagnostics and controller profiles on the latest sample only.
  const row = {};
  for (const key in v) if (key !== "boardRefreshId" && Number.isFinite(v[key])) row[key] = v[key];
  history.push(row);
  if (history.length > 1200) history.shift();
  drawMeters();
  const visible = dashboardVisible();
  if (visible) {
    paint();
    if (asusSetup?.busy && !setupBusy()) checkSetup(true);
    else paintSetup();
    if (page === "cooling") window.coolingTick?.(v);
    if (page === "migration") refreshMigration();
  }
  window.monitorTick?.(v, api, visible);
};
function render(key) {
  if (!ready) return;
  nav();
  paint();
  updateAnimation();
  main.replaceChildren();
  moving = moving && page === "home" && mode === "desk";
  const routes = {
    home,
    studio,
    profiles: profilesPage,
    migration,
    display,
    settings: settingsPage,
    diagnostic,
    cooling: () => window.drawCooling(main, api),
    monitor: () => window.drawMonitor(main, api, key),
  };
  const result = routes[page]();
  paintSetup();
  return result;
}

let razerHid = null, razerRead = 0, scanningRazer = false;
const hasRazer = () => zones.some(k => ["mouse", "keyboard", "dock"].includes(k));
const canScanRazer = () => ready && dashboardVisible() && !closing && !window.chromaSmoke && !window.benchmark &&
  !busy && !moving && !liveBusy() && !settling() && !stream && !dlg.open;

async function readRazer() {
  const ticket = ++razerRead;
  const next = hasRazer()
    ? await call("razer.check").catch(e => ({message:e.message}))
    : {message:"Aucun appareil Razer compatible connecté."};
  if (ticket !== razerRead || busy || liveBusy() || settling() || closing) return false;
  razer = next;
  return true;
}

// Use the existing sensor tick. Only a topology change requires a new inventory
// and a guarded feature read. Never apply the current scene on connection.
async function discoverRazer(products) {
  if (!Array.isArray(products) || scanningRazer || scanningDevices || !canScanRazer()) return;
  const signature = products.join(",");
  if (signature === razerHid) return;
  scanningRazer = true;
  try {
    const old = zones.join();
    if (razerHid !== null || products.length > 0 || hasRazer()) {
      await refresh();
      scanDeferred = false;
      lastCheck = lastScan = Date.now();
    }
    if (!canScanRazer() || !await readRazer() || !canScanRazer()) return;
    razerHid = signature;
    if (["diagnostic", "home", "migration"].includes(page)) render();
    if (old !== zones.join()) notify("Périphériques actualisés. Vérifie la sélection avant application.");
  } finally {
    scanningRazer = false;
  }
}

async function refresh(checked) {
  const previousSession = directSession;
  const [a, b, c, session, cam] = await Promise.all([
    call("inventory"),
    checked ?? call("rgb.check").catch(() => ({ devices: [] })),
    call("aura.status").catch(() => ({})),
    call("direct.status").catch(() => ({})),
    call("cam_direct.status").catch(() => ({})),
  ]);
  // Forget both receipts and delayed writes when an endpoint disappears
  // or is replaced. A late reply cannot confirm a newly attached device.
  const identity = (d, k) => d.devices.filter(item => item.zones.includes(k))
    .map(item => JSON.stringify([item.id, item.usb, item.name])).sort().join();
  for (const k of zones) {
    if (identity(inv, k) === identity(a, k)) continue;
    zoneGeneration.set(k, (zoneGeneration.get(k) || 0) + 1);
    for (const out of outputs.values()) {
      out.pending.delete(k);
      out.final.delete(k);
    }
    if (stream?.keys?.includes(k)) stopStream();
    if (k === "board") {
      cancelBoardProfile();
      towerSent = false;
    }
    if (k === "monitor") monitorLeds = 0;
    if (["mouse","keyboard","dock"].includes(k)) {
      ++razerRead;
      razer.ready = false;
      if (razer.lights) delete razer.lights[k];
      if (razer.lastRead) razer.lastRead = razer.lastRead.filter(r => r.zone !== k);
    }
    liveKeys = liveKeys.filter(key => key !== k);
    last = last.filter(result => result.zone !== k);
  }
  inv = a;
  status = b;
  aura = c;
  if (towerAccess !== "asking" && directSession === previousSession) {
    if (previousSession.active && !session.active && !closing) {
      cancelBoardProfile();
      towerSent = false;
    }
    directSession = session;
  }
  camSession = cam;
  zones = inv.devices.flatMap((d) => d.zones).filter((k) => Object.hasOwn(names, k) && (k !== "monitor" || rearEnabled));
  selection = selection.filter((k) => zones.includes(k));
  if (!selection.length) selection = [...zones];
  return zones;
}
function go(name, key) {
  moving = false;
  page = name;
  main.scrollTop = 0;
  return render(key);
}
async function action(key) {
  const [id, v] = key.split(":"),
    i = +v,
    sc = scene();
  if (installingSetup && ["lease","resumeAsus","aura","camLease","watchKraken","update"].includes(id))
    return notify("Attends la fin de l’installation ASUS.");
  switch (id) {
    case "authorizeControls":
      if (sensorPreview()) return requestSession();
      break;
    case "resumeTower":
      return resumeTower();
    case "installAsus":
      return installSetup();
    case "deferAsus":
      if (setupVisible() && !installingSetup) return deferSetup();
      break;
    case "close":
      if (lightAccess || (sensorPreview() && !sessionRequested)) dlg.close();
      break;
    case "nav":
      if (v === "settings") checkSetup(true);
      return go(v);
    case "mini":
    case "full":
    case "quit":
      if (id === "quit") return finishLighting();
      command(id);
      break;
    case "meter":
      return go("monitor", v);
    case "all":
      selection = [...zones];
      render();
      break;
    case "mode":
      mode = v;
      if (v === "tower" && zones.includes("board")) selection = ["board"];
      moving = false;
      render();
      break;
    case "move":
      moving = !moving;
      render();
      break;
    case "color":
      remember();
      setColor(v);
      recent();
      break;
    case "undo":
      if (!undo.length) return notify("Aucune modification à annuler.");
      {
        const previous = undo.pop();
        S.scene = previous.scene;
        if (!allow("board")) cancelBoardProfile();
        muted = false;
        render();
        liveScene(previous.keys);
      }
      break;
    case "lockZone":
    case "lock": {
      if (id === "lockZone" && !zones.includes(v)) return;
      const affected = id === "lockZone" ? [v] : selection;
      const lock = affected.some(allow);
      if (lock && affected.includes("board")) cancelBoardProfile();
      sc.locked = lock
        ? [...new Set([...sc.locked, ...affected])]
        : sc.locked.filter((k) => !affected.includes(k));
      render();
      break;
    }
    case "rgb":
      rgbDialog();
      break;
    case "favorite": {
      const c = raw(target());
      S.favorites = S.favorites.includes(c)
        ? S.favorites.filter((v) => v !== c)
        : [c, ...S.favorites].slice(0, 9);
      await save();
      render();
      break;
    }
    case "group":
      formName("Créer un groupe", "", (name) => S.groups.push({ name, zones: [...selection] }));
      break;
    case "groupPick":
      selection = S.groups[i].zones.filter((k) => zones.includes(k));
      if (!selection.length) selection = [...zones];
      render();
      break;
    case "ungroup":
      S.groups.splice(i, 1);
      await save();
      render();
      break;
    case "rename":
      formName("Nom de la zone", label(target()), (name) => (S.labels[target()] = name));
      break;
    case "pixel": {
      if (!allow(target())) return;
      const k = target(),
        n = k === "ring" ? 8 : k === "board" ? S.boardLeds : monitorLeds;
      remember();
      if (sc.pixels[k]) delete sc.pixels[k];
      else if (n) sc.pixels[k] = Array(n).fill(raw(k));
      liveScene();
      render();
      break;
    }
    case "reverse":
      if (!allow(target())) return;
      remember();
      sc.pixels[target()].reverse();
      liveScene();
      render();
      break;
    case "fill": {
      if (!allow(target())) return;
      const k = target();
      remember();
      sc.pixels[k] = sc.pixels[k].map((c, i, a) => mix(raw(k), sc.second, i / Math.max(1, a.length - 1)));
      liveScene();
      render();
      break;
    }
    case "layer":
      if (sc.layers.length >= 20) return notify("20 calques au maximum.");
      if (!picked().length) return notify("Sélection verrouillée.");
      remember();
      sc.layers.push({ zones: picked(), a: raw(target()), b: sc.second, at: 50 });
      sc.pausedLayers = sc.pausedLayers.filter(k => !picked().includes(k));
      liveScene();
      render();
      break;
    case "removeLayer":
      remember();
      liveScene(sc.layers.splice(i, 1)[0].zones);
      render();
      break;
    case "stream":
      toggleStream();
      break;
    case "ambient":
      if (ambient) {
        stopAmbient();
        render();
      } else startAmbient(sc.modes[target()] || sc.mode);
      break;
    case "save":
      saveAs();
      break;
    case "choose": {
      const p = profiles()[i];
      choose(p.name);
      if (p.cooling)
        dialog(
          "Charger aussi les courbes ?",
          "<p>Chroma chargera ces courbes dans l’éditeur. La régulation en cours est conservée jusqu’à une application explicite.</p>",
          "Charger",
          () => {
            S.cooling = clone(p.cooling);
            go("cooling");
          },
        );
      break;
    }
    case "use":
      choose(profiles()[i].name, true);
      break;
    case "delete": {
      const name = profiles()[i].name;
      dialog(
        "Supprimer ce profil ?",
        `<p>${esc(name)} et ses règles seront retirés de Chroma.</p>`,
        "Supprimer",
        async () => {
          S.profiles = S.profiles.filter((p) => p.name !== name);
          S.rules = S.rules.filter((r) => r.name !== name);
          if (S.active === name) choose("Violet");
          await save();
          render();
        },
      );
      break;
    }
    case "import": {
      const data = await call("profile.import");
      if (data)
        previewImport(
          data.profiles.map((p) => ({
            name: p.name,
            from: "Import local",
            scene: normalizeScene(p.scene),
            cooling: p.cooling,
          })),
          "Fichier Chroma",
        );
      break;
    }
    case "export": {
      if (await call("export", { value: exportProfiles() })) notify("Profils exportés.");
      break;
    }
    case "cam":
      previewImport(camProfiles(), "NZXT CAM · fixes par zone");
      break;
    case "asus": {
      const items = asusProfiles();
      if (items.length) previewImport(items, "ASUS Aura");
      else notify("Aucune couleur fixe active et vérifiable dans le profil ASUS.");
      break;
    }
    case "rollback": {
      let set = new Set(imported.map((p) => p.name));
      S.profiles = S.profiles.filter((p) => !set.has(p.name));
      S.rules = S.rules.filter((r) => !set.has(r.name));
      if (set.has(S.active)) choose("Violet");
      imported = null;
      await save();
      render();
      break;
    }
    case "rule":
      createRule();
      break;
    case "delRule":
      S.rules.splice(i, 1);
      await save();
      render();
      break;
    case "up":
      S.rules.unshift(...S.rules.splice(i, 1));
      await save();
      render();
      break;
    case "pause":
      paused = !paused;
      render();
      await rules();
      break;
    case "arm":
      if (!lightAccess && !rulePermit) return;
      if (rulePermit) {
        rulePermit = false;
        render();
      } else
        dialog(
          "Activer les envois automatiques ?",
          `<p>Les prochains changements de règle enverront la couleur instantanée à toutes les zones compatibles jusqu’à la fermeture de Chroma. La luminosité, les profils d’éclairage et les règles pourront modifier tes LED, y compris dans la zone de notification.</p>`,
          "Autoriser",
          () => {
            rulePermit = true;
            render();
          },
        );
      break;
    case "resend":
      if (!lightAccess) return;
      if (!picked().length) return notify("Sélection verrouillée.");
      if (picked().includes("board") && towerAccess !== "asking") towerAccess = "idle";
      liveScene();
      break;
    case "test":
      if (!lightAccess) return;
      testScene();
      break;
    case "toggle":
      if (!lightAccess) return;
      if (!zones.some(allow)) return notify("Zones verrouillées.");
      muted = !muted;
      liveScene(zones);
      render();
      break;
    case "usage": {
      const v = await call("usage");
      if (!$("#usage")) return;
      $("#usage").innerHTML =
        `<div class="stack">${v.drives.map((d) => `<div class="stack"><div class="spread">${esc(d.drive)} <small>${Math.round(d.free / 2 ** 30)} Gio libres sur ${Math.round(d.total / 2 ** 30)}</small></div><meter style="width:100%" min="0" max="${d.total}" value="${d.total - d.free}"></meter></div>`).join("")}</div>
 <div class="stack">${v.processes.map((p) => `<div class="spread"><b class="break">${esc(p.name)}</b> <small>${Math.round(p.bytes / 2 ** 20)} Mio</small></div>`).join("")}</div>`;
      break;
    }
    case "razer":
      await refresh();
      if (!await readRazer()) return;
      render();
      notify(razer.ready ? "Accès USB Razer prêt." : razer.message);
      break;
    case "quickLight":
      quickLight(v);
      break;
    case "camLease":
      await refresh();
      return camLeaseDialog();
    case "krakenAccess":
      dlg.close();
      return go("settings");
    case "watchKraken":
      return watchKraken();
    case "syncTower":
      return syncTower(v === "custom");
    case "resumeAsus": {
      if (busy || liveBusy() || settling() || closing || directSession.active || aura.active) return;
      cancelBoardProfile();
      const state = await call("direct.resume", {confirm:true});
      if (!state.ok) throw Error(state.message || "Reprise ASUS non confirmée.");
      towerAccess = "paused";
      towerSent = false;
      asusConsent = false;
      await call("access.tower",{enabled:false,confirm:true});
      delete S.asusHeld;
      await save();
      await refresh();
      render();
      return notify(state.message);
    }
    case "lease":
      if (!directSession.active && !asusConsent) return resumeTower();
      await refresh();
      if (directSession.active) leaseDialog();
      else if (towerAccess !== "asking") {
        stopStream();
        if (aura.active) return notify("Libère d’abord la session Aura.");
        await acquireTower();
        if (zones.includes("board") && allow("board")) liveScene(["board"]);
        render();
      }
      break;
    case "showFront":
      return go("display");
    case "frontRead":
      return readFront();
    case "frontToggle":
      return toggleFront();
    case "osdKey":
      return osdKey(v);
    case "screenRGB":
      if (!zones.includes("monitor")) return notify("PG32UCDMR absent");
      selection = ["monitor"];
      go("home");
      break;
    case "ddc": {
      notify("Lecture DDC/CI en cours…");
      imageState = await call("display.read");
      if (page === "display") display();
      notify(imageState.message);
      break;
    }
    case "vcpUndo": {
      const prev = imageUndo;
      dialog(
        "Rétablir la valeur précédente ?",
        `<p>${esc(prev.label)} · ${prev.value}</p>`,
        "Rétablir",
        async () => {
          const state = await call("display.read");
          if (!state.controls.some((c) => c.id === prev.id && c.value === prev.newValue && c.writable))
            throw Error("Valeur modifiée ou indisponible. Relis les valeurs avant toute intervention.");
          imageState = await call("display.set", { control: prev.id, value: prev.value, confirm: true });
          if (imageState.verified) imageUndo = null;
          notify(imageState.message);
          display();
        },
      );
      break;
    }
    case "vcp": {
      const value = +$("#ddc-" + v).value;
      const ctrl = imageState.controls.find((c) => c.id === v);
      dialog(
        "Modifier l’image du PG32UCDMR ?",
        `<p>${esc(ctrl.label)} · ${ctrl.value} → ${value}</p>`,
        "Appliquer",
        async () => {
          imageState = await call("display.set", { control: v, value, confirm: true });
          if (imageState.sent)
            imageUndo = { id: v, value: imageState.previous, newValue: value, label: ctrl.label };
          notify(imageState.message);
          display();
        },
      );
      break;
    }
    case "refresh":
      await refresh();
      await readRazer();
      render();
      notify("Inventaire actualisé.");
      break;
    case "aura":
      if (!lightAccess && !aura.active) return;
      dialog(
        aura.active ? "Libérer les appareils ASUS ?" : "Activer le contrôle ASUS ?",
        `<p>${esc(aura.message)}</p><p>Cette action concerne tous les appareils Aura, même si une seule zone est sélectionnée. L’effet précédent pourra nécessiter une nouvelle sélection dans Armoury Crate.</p>`,
        aura.active ? "Libérer" : "Activer",
        async () => {
          stopStream();
          cancelBoardProfile();
          aura = await call(aura.active ? "aura.stop" : "aura.start", { confirm: true });
          await refresh();
          render();
        },
      );
      break;
    case "saveLeds":
      if (!$("#leds").reportValidity()) return;
      if ((S.boardLeds || 120) !== (+$("#leds").value || 120) ||
          (S.outputMethod || "auto") !== $("#boardMethod").value) cancelBoardProfile();
      S.boardLeds = +$("#leds").value || null;
      S.outputMethod=$("#boardMethod").value;
      await save();
      notify("Configuration enregistrée.");
      break;
    case "update":
      if (openingUpdate) break;
      openingUpdate = true;
      try {
        const reply = await call("update.open");
        if (reply?.opened !== true) throw Error("Ouverture non confirmée.");
        notify("Assistant de mise à jour ouvert.");
      } catch (err) {
        dialog(
          "Assistant indisponible",
          `<p>${esc(err.message)}</p><p>Consulte le dépôt officiel de Chroma pour vérifier les versions disponibles.</p>`,
          "Voir sur GitHub",
          () => call("update.github"),
        );
      } finally {
        openingUpdate = false;
      }
      break;
    case "layoutReset":
      S.layout = {};
      await save();
      notify("Disposition restaurée.");
      break;
    case "backup":
      dialog(
        "Revenir à la sauvegarde précédente ?",
        "<p>Remplace les préférences et la liste de profils de Chroma. Aucun envoi matériel.</p>",
        "Restaurer",
        async () => {
          let prev = await call("settings.previous");
          cancelBoardProfile();
          rulePermit = false;
          ruleOriginal = ruleLive = null;
          stopStream();
          stopAmbient();
          imported = null;
          S = normalize(prev);
          theme();
          await save();
          render();
        },
      );
      break;
    case "report":
      if (!last.length) return notify("Aucun envoi pour le moment.");
      report(last);
      break;
  }
}
function normalize(data) {
  const s = {
    version: 1,
    active: "Violet",
    profiles: [],
    scene: model("#A900FF"),
    groups: [],
    rules: [],
    favorites: [],
    recent: [],
    layout: {},
    labels: {},
    ...data,
  };
  s.scene = normalizeScene(s.scene);
  s.profiles = s.profiles.map((p) => ({ ...p, scene: normalizeScene(p.scene) }));
  for (let k of ["recent", "favorites"]) s[k] = Array.isArray(s[k]) ? s[k].filter(valid) : [];
  if (!Array.isArray(s.rules)) s.rules = [];
  if (!Array.isArray(s.groups)) s.groups = [];
  return s;
}
document.addEventListener("click", (e) => {
  pulse = performance.now();
  if (animator == null) updateAnimation();
  const item = e.target.closest("[data-act],[data-zone],[data-device]");
  if (!item) return;
  if (item.dataset.act) {
    const key = item.dataset.act;
    action(key).catch((e) => notify(e.message));
    if (e.detail === 0 && /^(lockZone:|lock$|mode:|nav:)/.test(key))
      $("[data-act=" + CSS.escape(key) + "]")?.focus({ preventScroll: true });
    return;
  }
  if (item.dataset.zone || item.dataset.device) {
    selectZone(item.dataset.zone || item.dataset.device, e.ctrlKey || e.shiftKey);
    if (e.detail === 0 && item.dataset.zone)
      $("[data-zone=" + CSS.escape(item.dataset.zone) + "]")?.focus({ preventScroll: true });
  }
});
window.visibility = (v) => {
  const wasHidden = hidden;
  hidden = !v;
  updateAnimation();
  if (hidden) {
    stopAmbient();
    stopStream();
    paintSetup();
  } else {
    requestSessionAtStartup();
    prepareTowerAtLaunch();
    checkSetup(wasHidden);
    if (ready && !mini && !window.chromaSmoke && !window.benchmark && !liveBusy() && !settling()) {
      if (Array.isArray(sample.razer_hid) && sample.razer_hid.join(",") !== razerHid)
        discoverRazer(sample.razer_hid).catch(() => {}).finally(paintSetup);
      else readRazer().then(ok => {
        if (ok && page === "diagnostic" && canScanRazer()) render();
      }).finally(paintSetup);
    }
    resumeDashboard();
  }
};
window.trayAction = (cmd) => {
  // An explicit reopen can arrive before the first inventory has returned.
  window.trayStart = false;
  mini = cmd === "mini";
  window.visibility(true);
  document.body.classList.toggle("mini", mini);
  if (cmd === "profiles" || cmd === "sensors") go(cmd === "sensors" ? "monitor" : "profiles");
  else if (cmd === "toggle" && lightAccess) action("toggle");
};
document.addEventListener("visibilitychange", () => {
  updateAnimation();
  if (document.hidden) paintSetup();
  else {
    requestSessionAtStartup();
    prepareTowerAtLaunch();
    checkSetup();
    resumeDashboard();
  }
});
document.addEventListener("close", paintSetup, true);
function smoke(report) {
  command("smoke", { report });
}
window.addEventListener("error", (e) => {
  if (window.chromaSmoke) smoke({ ok: false, error: e.message, line: e.lineno });
  else notify(e.message);
});
window.addEventListener("unhandledrejection", (e) => {
  if (window.chromaSmoke) smoke({ ok: false, error: String(e.reason) });
  else notify(e.reason?.message || String(e.reason));
});
async function init() {
  main.innerHTML =
    '<div class="pad stack"><h2>RustCore Chroma</h2><p class="muted">Lecture des périphériques…</p></div>';
  const [value, info] = await Promise.all([call("settings.get"), call("status", {skipProfile:true}), refresh()]);
  S = normalize(value);
  savedSettings = JSON.stringify(S);
  appVersion = info.version || "inconnue";
  boot = info.startup?.enabled || false;
  startupAvailable = typeof info.startup?.enabled === "boolean";
  theme();
  ready = true;
  drawMeters();
  render();
  if (window.trayStart) window.visibility(false);
  requestSessionAtStartup();
  if (window.benchmark) {
    const delay = (ms) => new Promise((r) => setTimeout(r, ms));
    await delay(16500);
    choose("Jeu");
    await delay(14500);
    window.visibility(false);
    await delay(11500);
    smoke({ ok: true, samples: history.length, hardwareWrites: 0 });
    return;
  }
  if (window.chromaSmoke) {
    const log = {};
    for (const p of Object.keys(pages)) {
      await go(p);
      log[p] = main.textContent.trim().length;
    }
    await go("home");
    smoke({
      ok: Array.isArray(zones) && Object.values(log).every((n) => n > 20),
      pages: log,
      zones,
      cam: inv.cam?.available,
      aura: aura.available,
    });
    return;
  }
  // No service request or automatic hardware acquisition on startup.
  checkSetup();
  if (Array.isArray(sample.razer_hid))
    discoverRazer(sample.razer_hid).catch(() => {}).finally(paintSetup);
  else readRazer().finally(paintSetup);
  setInterval(rules, 5000);
  lastCheck = lastScan = Date.now();
  setInterval(pollDevices, 20000);
}

let lastCheck = 0, lastScan = 0, scanningDevices = false, scanDeferred = false;
async function pollDevices() {
  if (scanningDevices || !ready || closing) return;
  // Continue tracking devices while rules can send colours in the background.
  if (!dashboardVisible() && !rulePermit) {
    scanDeferred = true;
    return;
  }
  if (busy || liveBusy() || settling() || scanningRazer || dlg.open) return;
  const now = Date.now(), delta = now - lastCheck;
  if (!scanDeferred && delta >= 0 && delta < 19000) return;
  const resumed = scanDeferred;
  scanningDevices = true;
  try {
    const b = await call("rgb.check");
    let changed = JSON.stringify(status) !== JSON.stringify(b);
    status = b;
    if (resumed || changed || delta > 42000 || now - lastScan >= 60000) {
      const old = zones.slice();
      const oldRazer = JSON.stringify(inv.devices.filter(d => d.usb?.startsWith("1532:")));
      const before = JSON.stringify([inv.devices, inv.conflicts, inv.displays]);
      await refresh(b);
      if (oldRazer !== JSON.stringify(inv.devices.filter(d => d.usb?.startsWith("1532:"))))
        await readRazer();
      lastScan = now;
      changed ||= before !== JSON.stringify([inv.devices, inv.conflicts, inv.displays]);
      if (changed && ["diagnostic", "home", "migration"].includes(page) &&
          !moving && !busy && !liveBusy() && !dlg.open) render();
      if (old.join() !== zones.join())
        notify("Périphériques actualisés. Vérifie la sélection avant application.");
    }
    lastCheck = now;
    scanDeferred = false;
  } finally {
    scanningDevices = false;
  }
}
init().catch((e) => {
  main.innerHTML = `<div class="pad stack"><h2>Chargement interrompu</h2><p>${esc(e.message)}</p></div>`;
  if (window.chromaSmoke) smoke({ ok: false, error: e.message });
});
// Raccourcis physiques distincts des profils et de l’aperçu.

const hasDisplay = () => inv.devices.some(d=>d.zones.includes("monitor"));
const outputMethods = {auto:"Direct · carte et ventilateurs", static:"Fixe embarqué · B550-F", gen1:"Compatibilité ARGB Gen1 · testée", fixed:"Carte et prises 12 V seules"};
function directOptions(board, method=S.outputMethod, n=S.boardLeds) {
  if (!board || method==="fixed") return {};
  return {boardLeds: n || 120, ...(method==="gen1"?{boardGen1:true}:method==="static"?{boardStatic:true}:{})};
}
function lightsToolbar(){
  return `<div class="lightbar">
  ${zones.includes("board")?button("quickLight:board","PcCase",lightAccess ? "Allumer la tour" : "Couleur de la tour","small"):""}
  ${hasDisplay()?button("showFront","Monitor","Logo et pied","small"):""}
  ${zones.includes("ring")?button("quickLight:kraken","Droplets","Kraken","small"):""}
  ${zones.includes("board")?button("syncTower:custom","Palette","Couleur commune","small"):""}
  ${directSession.active?button("lease","Plug","Rendre à ASUS","flat small"):
    lightAccess && !asusConsent && zones.includes("board") ? button("resumeTower", "Plug", "Reprendre la tour", "small") : ""}
  ${camSession.active?button("camLease","Plug","Rendre à NZXT","flat small"):""}
  </div>`;
}
const pauseNote = "Chroma peut suspendre le service d’éclairage ASUS. La ventilation reste active.";
function leaseDialog(){
  dialog("Relancer le service ASUS ?", "<p>Les effets de LightingService pourront remplacer les couleurs envoyées par Chroma.</p>", "Rendre à ASUS",async()=>{
    if (busy || liveBusy() || settling()) throw Error("Attends la fin des envois lumineux.");
    $("#modalError").textContent="Vérification du service en cours…";
    stopStream();
    towerAccess = "paused";
    cancelBoardProfile();
    const r = await call("direct.stop",{confirm:true});
    await refresh();
    if (!r.ok || r.active) throw Error(r.message || "Le service ASUS n’a pas repris.");
    asusConsent = false;
    await call("access.tower",{enabled:false,confirm:true});
    delete S.asusHeld;
    towerSent = false;
    await save();
    render();notify(r.message);
  });
}
// Les raccourcis mettent à jour les seules zones choisies de la scène de travail.
// Les profils enregistrés restent indépendants.
function quickFixed(colors) {
  const keys = Object.keys(colors).filter(k => zones.includes(k) && allow(k) && valid(colors[k]) &&
    (k !== "monitor" || rearEnabled));
  if (!keys.length) return;
  const sc = scene();
  muted = false;
  if (!sc.master && keys.some(k => colors[k] !== "#000000")) sc.master = 100;
  for (const k of keys) {
    sc.colors[k] = colors[k];
    sc.modes[k] = "fixed";
    if (sc.levels[k] === 0 && colors[k] !== "#000000") sc.levels[k] = 100;
    if (sc.pixels[k]) sc.pixels[k].fill(colors[k]);
    if (!sc.pausedLayers.includes(k) && sc.layers.some(l => l.zones.includes(k))) sc.pausedLayers.push(k);
  }
  paint();
  updateAnimation();
  queueLive(current(keys), true);
}
const quickSwatches = (attr) => `<div class="swatches">${["#A900FF","#1D68FF","#00C2FF","#00DB75","#FFBB20","#FF5100","#FA2975","#FFFFFF","#000000"]
  .map(c=>`<button type="button" style="background:${c}" data-${attr}="${c}" aria-label="${c}"></button>`).join("")}</div>`;
function bindQuick(picker, field, attr, apply) {
  function pick(value) {
    const c = value.trim().replace(/^#?/,"#").toUpperCase();
    if (!valid(c)) return;
    picker.value = field.value = c;
    apply(c);
  }
  picker.oninput = () => pick(picker.value);
  field.oninput = () => pick(field.value);
  for (const b of $$("[data-" + attr + "]")) b.onclick = () => pick(b.dataset[attr]);
}
function quickLight(targetId) {
  const board = targetId === "board", kraken = targetId === "kraken";
  const keys = (kraken ? ["ring","logo"] : [targetId]).filter(k => zones.includes(k) && allow(k));
  if (!keys.length) return notify("Zone absente ou verrouillée.");
  const initial = raw(keys[0]);
  const title = board ? "Tour et ventilateurs" : kraken ? "Éclairage Kraken" : "Dos de l’écran";
  dialog(title, `<p>${lightAccess ? "Couleur en direct" : "Aperçu uniquement"} · ${esc(keys.map(label).join(" et "))}</p>
    <div class="row"><input aria-label="Couleur fixe" type="color" id="qc" value="${initial}">
    <input class="hex" aria-label="Couleur HEX" maxlength="7" id="qhex" value="${initial}"></div>
    ${quickSwatches("quick")}
    ${board && !aura.active ? `<label class="stack">Sortie<select id="qmode">${choices(outputMethods,S.outputMethod || "auto")}</select></label>
      <small>La sortie Gen1 change le protocole de la prise adressable.</small>` : ""}
    <small>Couleur mémorisée dans l’éditeur.</small><small id="liveNote" role="status">${board && needsTowerAccess() ? "Rouvre Chroma pour rétablir l’accès ASUS." : ""}</small>`, null);
  const apply = c => {
    if ($("#qmode")) S.outputMethod = $("#qmode").value;
    S.quickColors = {...S.quickColors, [targetId]:c};
    quickFixed(Object.fromEntries(keys.map(k => [k,c])));
  };
  bindQuick($("#qc"), $("#qhex"), "quick", apply);
  if ($("#qmode")) $("#qmode").onchange = () => apply($("#qc").value.toUpperCase());
}
function krakenMetrics(v) {
  if (v.kraken_online === false)
    return v.kraken_watch_message || v.reasons?.liquid_temp || v.reasons?.pump_rpm || "Relevé USB indisponible.";
  if (![v.liquid_temp, v.pump_rpm, v.fan_rpm].some(Number.isFinite))
    return "En attente d’un relevé du liquide et des vitesses.";
  const temperature = Number.isFinite(v.liquid_temp) ? v.liquid_temp.toLocaleString("fr-FR") + " °C" : "—";
  const speed = rpm => Number.isFinite(rpm) ? rpm + " tr/min" : "—";
  return `Liquide ${temperature} · Pompe ${speed(v.pump_rpm)} · Ventilateur ${speed(v.fan_rpm)}`;
}
function krakenState(v) {
  if (v.kraken_online === false) return "Kraken indisponible · nouvel essai au prochain relevé";
  if (v.kraken_watching) return "Suivi USB exclusif actif";
  if (!v.kraken_online) return "Détection des sondes USB…";
  return v.kraken_shared ? "Sondes USB actives · lecture partagée" : "Sondes USB actives · lecture automatique";
}
function krakenPanel(v = sample) {
  const active = camSession.active, watch = v.kraken_watching;
  const transition = ["starting","restoring","unavailable"].includes(camSession.phase);
  const available = v.kraken_online && v.kraken_cam_active === false && !transition;
  const canStart = available && !active;
  const showSession = active || transition || camSession.phase === "error";
  const light = status.devices.find(d => d.id === "kraken");
  return `<h2>Kraken NZXT</h2>
    <div class="sm ${v.kraken_online ? "good" : "muted"}" id="krakenState">${esc(krakenState(v))}</div>
    <div class="box sm" id="krakenReading" role="status">${esc(krakenMetrics(v))}</div>
    <small>${v.kraken_cam_active ? "NZXT CAM est actif. Chroma lit les sondes sans prendre le contrôle du Kraken." :
      "Chroma relève les mesures directement en USB, sans modifier la vitesse de la pompe ni du ventilateur."}</small>
    ${showSession && camSession.message ? `<div class="box sm ${active ? "" : "warn"}">${esc(camSession.message)}</div>` : ""}
    ${available && light?.ready ? button("quickLight:kraken","Droplets","Couleur du Kraken","small") : ""}
    ${active || watch || canStart ? `<details id="krakenAdvanced" ${active || watch ? "open" : ""}><summary>Accès USB avancé</summary>
    <p class="sm muted">Le suivi exclusif vérifie la continuité de la connexion. La lecture automatique suffit pour consulter les sondes.</p>
    ${active ? "" : button("watchKraken","Activity",watch ? "Revenir au suivi automatique" : "Vérifier la continuité USB…","small")}
    ${active || (canStart && v.cam_service_active === true) ? button("camLease","Plug",active ? "Relancer CAMService" : "Suspendre CAMService…","small") : ""}
    </details>` : ""}`;
}
function updateKrakenPanel(v) {
  const previous = camSession;
  if (v.cam_session) camSession = v.cam_session;
  const panel = $("#krakenPanel");
  if (previous.active && !camSession.active)
    notify(camSession.message || "La session Kraken a pris fin.");
  if (!panel) return;
  const controls = JSON.stringify([v.kraken_online, v.kraken_watching, v.kraken_cam_active, v.cam_service_active,
    camSession.phase, camSession.active, camSession.message, status.devices.find(d => d.id === "kraken")?.ready]);
  if (panel.dataset.controls !== controls) {
    const expanded = $("#krakenAdvanced")?.open;
    panel.dataset.controls = controls;
    panel.innerHTML = krakenPanel(v);
    if (expanded && $("#krakenAdvanced")) $("#krakenAdvanced").open = true;
    return;
  }
  $("#krakenState").textContent = krakenState(v);
  $("#krakenState").className = v.kraken_online ? "sm good" : "sm muted";
  $("#krakenReading").textContent = krakenMetrics(v);
}
function watchKraken() {
  const start = !sample.kraken_watching;
  dialog(start ? "Vérifier la continuité USB ?" : "Revenir au suivi automatique ?",
    `<p>${start ? "Chroma surveillera aussi les déconnexions et les changements de service pendant cette session. Un conflit interrompt ce contrôle renforcé." : "La lecture automatique du liquide et des vitesses reste active."}</p>`,
    start ? "Démarrer le suivi" : "Suivi automatique", async () => {
      const reading = await call(start ? "kraken.watch" : "kraken.unwatch", {confirm:true});
      sample = {...sample, liquid_temp:null, fan_rpm:null, pump_rpm:null, ...reading};
      render();
      notify(reading.kraken_watch_message);
    });
}
function camLeaseDialog() {
  const start = !camSession.active;
  dialog(start ? "Accès direct au Kraken" : "Rendre le Kraken à NZXT ?",
    start ? `<p>Quitte NZXT CAM depuis son icône près de l’horloge. Vérifie que le refroidissement fonctionne sans l’application.</p>
    <p>Après contrôle des sondes, Chroma suspendra CAMService. Le suivi continue en arrière-plan. Les effets et profils logiciels de CAM peuvent s’interrompre.</p>
    <div class="box warn sm">Chroma rétablit le service à la sortie, après 8 h ou après 25 s sans mesures valides. Rouvre toi-même NZXT CAM pour retrouver ses profils. Cette session ne valide pas une désinstallation.</div>` :
    "<p>Chroma rétablira CAMService et reviendra à la lecture automatique des sondes.</p>",
    start ? "Vérifier et activer" : "Relancer le service", async () => {
      stopStream();
      $("#modalError").textContent = start ? "Lecture du Kraken et vérification de CAMService…" : "Retour du service en cours…";
      const r = await call(start ? "cam_direct.start" : "cam_direct.stop",{confirm:true});
      await refresh();
      render();
      if (!r.ok || !!r.active !== start) throw Error(r.message || "Vérifie l’état de CAMService.");
      notify(r.message);
    });
}
function syncTower(custom = false) {
  if (!zones.includes("board") || !allow("board")) return notify("Tour absente ou verrouillée.");
  const screen = rearEnabled && zones.includes("monitor") && allow("monitor");
  const kraken = ["ring","logo"].every(k => zones.includes(k) && allow(k));
  const accessories = ["keyboard","mouse","dock"].filter(k => zones.includes(k) && allow(k));
  const apply = c => {
    const colors = {board:c};
    S.quickColors = {...S.quickColors, board:c};
    if (custom && screen && $("#syncScreen").checked) colors.monitor = S.quickColors.monitor = c;
    if (kraken && (!custom || $("#syncKraken").checked))
      colors.ring = colors.logo = S.quickColors.kraken = c;
    if (!custom) {
      S.boardLeds = 120;
      S.outputMethod = "gen1";
      if ($("#leds")) $("#leds").value = "120";
      if ($("#boardMethod")) $("#boardMethod").value = "gen1";
    }
    if (custom && $("#syncRazer")?.checked)
      for (const k of accessories) colors[k] = c;
    quickFixed(colors);
  };
  if (!custom) return apply("#A900FF");
  const initial = raw("board");
  dialog("Couleur commune",
    `<div class="row"><input aria-label="Couleur commune" type="color" id="syncColor" value="${initial}"><input aria-label="Couleur HEX" class="hex" id="syncHex" maxlength="7" value="${initial}"><b>Tour et ventilateurs</b></div>
    ${quickSwatches("common")}
    ${screen ? check("syncScreen","Inclure le dos de l’écran") : ""}
    ${kraken ? check("syncKraken","Logo et anneau du Kraken",true) : ""}
    ${accessories.length ? check("syncRazer",accessories.map(label).join(" · "),true) : ""}
    <small>${lightAccess ? "Envoi immédiat et mémorisation dans l’éditeur." : "Aperçu uniquement."}</small><small id="liveNote" role="status">${needsTowerAccess() ? "Rouvre Chroma pour rétablir l’accès ASUS." : ""}</small>`, null);
  bindQuick($("#syncColor"), $("#syncHex"), "common", apply);
  for (const el of $$("#syncKraken, #syncScreen, #syncRazer"))
    el.onchange = () => { if (el.checked) apply($("#syncColor").value.toUpperCase()); };
}
function asusControls() {
  const active = directSession.active;
  const access = directSession.access === "relay" && directSession.ok === false ? "Accès au relais ASUS à vérifier" :
    directSession.access === "relay" ? "Relais ASUS installé · accès automatique" :
    directSession.access === "direct" ? "Accès direct autorisé" :
    directSession.access === "session" ? "Accès ASUS autorisé pour cette session" :
    asusSetup?.installed ? "Module ASUS installé" :
    "Rouvre Chroma pour rétablir l’accès Windows.";
  const taken = status.devices.some(d => d.id === "board" && d.detected !== false &&
    d.conflicts?.length === 1 && d.conflicts[0] === "ASUS LightingService");
  const detail = active ? "USB direct en cours. Le service de ventilation reste actif."
    : taken ? pauseNote
    : "L’accès direct nécessite des interfaces USB disponibles.";
  return `<h2>Contrôle ASUS</h2>
    <p class="sm">${esc(access)}</p>
    <div id="asusSetupSettings">${setupContent(true)}</div>
    <p>${aura.active ? "Session Aura en cours" : active ? "Contrôle par Chroma" : aura.available ? "Service Aura disponible" : "Service Aura non détecté"}</p>
    <p class="muted">${detail}</p>
    ${!active && !taken && S.asusHeld && directSession.access === "relay" && !aura.active ? button("resumeAsus", "Plug", "Rendre le contrôle à ASUS", "flat small") : ""}
    ${towerError || directSession.phase === "error" ? `<div class="box warn" role="status">${esc(towerError || directSession.message)}</div>` : ""}
    ${active || taken ? button("lease","Plug",active ? "Rendre le contrôle à ASUS" : "Accès exclusif…","primary") : ""}
    ${!active && aura.message ? `<div class="box warn">${esc(aura.message)}</div>` : ""}
    ${(aura.devices || []).map((d) => `<div class="spread">${esc(d.name)}<small>${esc(d.lights)} LED</small></div>`).join("")}
    ${aura.available && !active ? button("aura", "Plug", aura.active ? "Libérer la session" : "Essayer le SDK Aura…", "small") : ""}`;
}
function updateAsusPanel(next) {
  // Le relevé peut précéder la réponse de direct.start ou de direct.stop.
  if (towerAccess === "asking") return;
  const previous = directSession;
  directSession = next;
  if (previous.phase === next.phase && previous.access === next.access && !!previous.active === !!next.active) return;
  if (previous.active && !next.active && !closing) {
    cancelBoardProfile();
    towerSent = false;
    if (towerAccess === "paused") return;
    towerAccess = "recover";
    stopStream();
    notify(next.message || "La session ASUS a pris fin.");
    refresh().then(() => {
      if ($("#asusPanel")) $("#asusPanel").innerHTML = asusControls();
      if (page === "home" && !moving && !busy) render();
    }).catch(e => notify(e.message));
  }
  if ($("#asusPanel")) $("#asusPanel").innerHTML = asusControls();
}
function frontPanel() {
  const valid = typeof frontState?.value === "boolean";
  const status = valid ? (frontState.value ? "Voyant activé" : "Voyant éteint") : frontState?.message || "Statut du voyant inconnu";
  return `<div class="spread"><b role="status">${esc(status)}</b>${button("frontRead","RefreshCw",valid?"Relire":"Lire le voyant","small")}</div>
    ${valid ? button("frontToggle","Power",frontState.value?"Éteindre le voyant":"Allumer le voyant","primary") : ""}`;
}
async function readFront() {
  if (osdBusy) return;
  osdBusy = true;
  try {
    $("#frontPanel").textContent = "Lecture du voyant…";
    frontState = await call("front.read");
  } catch(e) { frontState = {message:e.message}; }
  finally {
    osdBusy = false;
    if ($("#frontPanel")) $("#frontPanel").innerHTML = frontPanel();
  }
}
function toggleFront() {
  if (osdBusy || typeof frontState?.value !== "boolean") return;
  const expected = frontState.value;
  dialog(expected ? "Éteindre le voyant avant ?" : "Allumer le voyant avant ?",
    "<p>Chroma changera uniquement l’indicateur d’alimentation du PG32UCDMR puis relira sa valeur. L’image, le dos et la projection garderont leurs réglages.</p>",
    expected ? "Éteindre le voyant" : "Allumer le voyant", async () => {
      if (osdBusy) throw Error("Attends la fin de la commande.");
      osdBusy = true;
      try {
        const r = await call("front.set",{value:!expected,expected,confirm:true});
        if (!r.ok || !r.verified || r.value !== !expected) throw Error(r.message || "Relis le voyant.");
        frontState = r;
        notify("État du voyant confirmé par l’écran.");
      } catch(e) {frontState = {message:e.message};throw e;}
      finally {
        osdBusy = false;
        if ($("#frontPanel")) $("#frontPanel").innerHTML = frontPanel();
      }
    });
}
async function osdKey(key) {
  if (osdBusy || !$("#osdFeedback")) return;
  osdBusy = true;
  const msg = $("#osdFeedback");
  msg.textContent = "Envoi de la touche…";
  try {
    const r = await call("front.osd",{key,confirm:true});
    msg.textContent = r.message || "Vérifie le menu sur le moniteur.";
  } catch (e) { msg.textContent = e.message; }
  finally { osdBusy = false; }
}
