(function () {
  "use strict";
  const labels = {
    kraken_fan: ["Radiateur", "Kraken X2 · PWM", "fan_rpm"],
    kraken_pump: ["Pompe", "Kraken X2 · PWM", "pump_rpm"],
    cha1: ["Prise boîtier 1", "CHA_FAN1"],
    cha2: ["Prise boîtier 2", "CHA_FAN2"],
    cha3: ["Prise boîtier 3", "CHA_FAN3"],
    cpu: ["Prises CPU", "CPU_FAN + OPT"],
    aio: ["Prise AIO", "AIO_PUMP"],
    gpu: ["Carte graphique", "Commande GPU", "gpu_fan"],
  };
  const presets = {
    quiet: "Silencieux",
    balanced: "Équilibré",
    performance: "Performance",
    custom: "Personnalisé",
  };
  const sources = { liquid: "Liquide", cpu: "CPU", gpu: "GPU", max: "Maximum CPU / GPU" };
  const faults = {
    "": "Aucun incident",
    missing: "Sonde absente",
    stale: "Mesure périmée",
    low_rpm: "Rotation trop lente",
    hot: "Surchauffe",
    usb: "Perte USB",
    write: "Échec d’écriture",
    crash: "Arrêt brutal",
  };
  const esc = (x) =>
    String(x ?? "").replace(
      /[<>"'&]/g,
      (k) => ({ "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;", "&": "&amp;" })[k],
    );
  const options = (o, k) =>
    Object.entries(o)
      .map(([v, n]) => `<option value="${esc(v)}"${k === v ? " selected" : ""}>${esc(n)}</option>`)
      .join("");
  const clamp = (x, lo, hi) => Math.max(lo, Math.min(hi, Math.round(Number(x) || 0)));
  const display = (x, unit) =>
    Number.isFinite(x) ? `${x.toLocaleString("fr-FR", { maximumFractionDigits: 1 })} ${unit}` : "—";
  const icon = (key) => {
    const shape =
      key === "kraken_pump" || key === "aio"
        ? '<path d="M12 2c-2 4-7 9-7 13a7 7 0 0 0 14 0c0-4-5-9-7-13Z"/><path d="M9 15a3 3 0 0 0 3 3"/>'
        : '<circle cx="12" cy="12" r="2.2"/>' +
          [0, 90, 180, 270]
            .map(
              (n) =>
                `<path transform="rotate(${n} 12 12)" d="M11 9C10 6 11 2 15 2c2 0 4 2 3 3-2 2-4 2-4 4"/>`,
            )
            .join("");
    return `<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true">${shape}</svg>`;
  };

  let generation = 0;
  window.drawCooling = async function (container, api) {
    const instance = ++generation;
    window.coolingTick = () => {};
    container.innerHTML = '<div class="cc-root">Lecture des canaux…</div>';
    const root = container.querySelector(".cc-root");
    const alive = () => instance === generation && root.isConnected;
    const $ = (s) => root.querySelector(s),
      $$ = (s) => [...root.querySelectorAll(s)];
    const guard =
      (fn) =>
      async (...args) => {
        try {
          return await fn(...args);
        } catch (e) {
          if (alive()) api.toast(String(e.message || e));
        }
      };
    const inv = api.inventory() || {},
      has = (id) => inv.devices?.some((d) => d.id === id);
    const kraken = has("kraken"),
      board = /^ROG STRIX B550-F GAMING$/i.test(inv.board?.trim() || "");
    let catalog;
    try {
      catalog = await api.call("cooling.catalog");
    } catch (e) {
      if (alive()) root.textContent = `Moteur thermique indisponible. ${e.message || e}`;
      return;
    }
    if (!alive()) return;
    const channels = catalog.channels.filter((c) =>
      c.id.startsWith("kraken") ? kraken : c.id === "gpu" ? !!inv.gpu : board,
    );
    if (!channels.length) {
      root.textContent =
        "Aucun canal documenté pour les appareils détectés. Rafraîchis l’inventaire après reconnexion.";
      return;
    }
    const saved = api.getSettings().cooling;
    const entries = structuredClone(
      saved?.version === 1 &&
        saved.channels &&
        typeof saved.channels === "object" &&
        !Array.isArray(saved.channels)
        ? saved.channels
        : {},
    );
    let channel = channels.find((c) => c.id === saved?.selected) || channels[0],
      p,
      preset,
      branch = "points";
    let mem = null,
      updated = 0,
      seq = 0,
      layoutSeq = 0,
      graphDrag = null,
      dirty = false,
      result = null,
      busy = false;
    let sim = false,
      fault = "",
      sample = api.sample() || {};
    const beforeImport = new Map();
    const demo = {
      cpu_temp: 54,
      gpu_temp: 62,
      liquid_temp: 32,
      fan_rpm: 980,
      pump_rpm: 2050,
      gpu_fan: 55,
      age_ms: 0,
    };
    const input = () => (sim ? demo : sample);
    const available = () => channels.map((c) => c.id);
    const name = (c) =>
      String(entries[c.id]?.mapping?.name || "")
        .trim()
        .slice(0, 32) || labels[c.id][0];
    const axis = () => catalog.limits[p.source];
    const activeSensor = () => (p.source === "max" ? (branch === "gpu_points" ? "gpu" : "cpu") : p.source);
    const rpm = (c) => display(input()[labels[c.id][2]], c.id === "gpu" ? "%" : "tr/min");
    const model = (channel, preset = "balanced", source) =>
      api.call("cooling.preset", { channel, preset, source });
    const validate = (profile) => api.call("cooling.validate", { profile });
    const markDirty = () => {
      dirty = true;
      const el = $("#cc-save");
      if (el) {
        el.disabled = false;
        el.textContent = "Enregistrer les réglages";
      }
    };
    const touch = () => {
      preset = "custom";
      markDirty();
      mem = null;
      result = null;
      seq++;
      if ($("#cc-rows")) $("#cc-rows").replaceChildren();
      if ($("#cc-cam-diff")) $("#cc-cam-diff").innerHTML = camDiff(camCurve());
      $$("#cc-presets button").forEach((b) => b.setAttribute("aria-pressed", String(b.value === preset)));
      updateMethod();
    };
    const remember = () => {
      if (!p) return;
      const slot = entries[channel.id];
      entries[channel.id] = { profile: structuredClone(p), preset, mapping: slot?.mapping || {} };
    };
    const switchChannel = async (c) => {
      remember();
      const ticket = ++layoutSeq;
      let next,
        variant = entries[c.id]?.preset || "balanced";
      if (entries[c.id]?.profile) {
        try {
          next = (await validate(entries[c.id].profile)).profile;
          if (next.channel !== c.id) throw Error("Mauvais canal");
        } catch {
          next = null;
          variant = "balanced";
          api.toast("Courbe incompatible. Aperçu équilibré chargé sans modifier le fichier enregistré.");
        }
      }
      if (!next) next = await model(c.id);
      if (!alive() || ticket !== layoutSeq) return;
      channel = c;
      p = next;
      preset = Object.hasOwn(presets, variant) ? variant : "balanced";
      branch = "points";
      mem = result = null;
      seq++;
      render();
    };
    const updateMethod = () => {
      if (!$("#cc-method")) return;
      const onboard =
        channel.id.startsWith("kraken") &&
        p.source === "liquid" &&
        !(p.hysteresis + p.rise + p.fall + p.smoothing);
      $("#cc-method").textContent = onboard
        ? "Courbe autonome à vérifier · firmware 4 ou ultérieur"
        : "Simulation logicielle · nécessite le moteur actif";
    };
    const coords = () => {
      const w = Math.max(310, Math.round($("#cc-svg")?.clientWidth || 540));
      const h = 224,
        left = 38,
        right = w - 19,
        top = 16,
        bottom = h - 29;
      return {
        w,
        h,
        left,
        right,
        top,
        bottom,
        x: (t) => left + ((right - left) * (clampFloat(t, 20, axis()) - 20)) / (axis() - 20),
        y: (d) => bottom - ((bottom - top) * clampFloat(d, 0, 100)) / 100,
        temp: (x) => 20 + ((x - left) * (axis() - 20)) / (right - left),
        duty: (y) => (100 * (bottom - y)) / (bottom - top),
      };
    };
    function clampFloat(t, a, b) {
      return Math.max(a, Math.min(b, t));
    }
    const graph = () => {
      const svg = $("#cc-svg");
      if (!svg || !p) return;
      const { w, h, left, right, top, bottom, x, y } = coords();
      svg.setAttribute("viewBox", `0 0 ${w} ${h}`);
      const points = p[branch];
      const path = (curve) => curve.map(([tx, dy], i) => `${i ? "L" : "M"}${x(tx)} ${y(dy)}`).join(" ");
      const line = p.fixed === null ? path(points) : `M${left} ${y(p.fixed)}H${right}V${top}`;
      const alt = branch === "points" ? p.gpu_points : p.points;
      const xticks = axis() === 50 ? [20, 25, 30, 35, 40, 45, 50] : [20, 30, 40, 50, 60, 70, 85];
      const sensor = activeSensor(),
        t = input()[sensor + "_temp"];
      const marker = Number.isFinite(t) && result?.fault !== "stale";
      const duty = result?.duty;
      const dy = Number.isFinite(duty) ? y(duty) : null;
      const other = p.source === "max" && result?.sensor && result.sensor !== sensor;
      const tx = marker ? x(t) : 0;
      svg.innerHTML = `<defs><linearGradient id="cc-shade" x1="0" x2="0" y1="0" y2="1"><stop stop-color="var(--accent)" stop-opacity=".24"/><stop offset="1" stop-color="var(--accent)" stop-opacity=".015"/></linearGradient></defs>
        ${[0, 25, 50, 75, 100].map((d) => `<line class="cc-rule" x1="${left}" y1="${y(d)}" x2="${right}" y2="${y(d)}"/><text x="${left - 8}" y="${y(d) + 4}" text-anchor="end">${d}%</text>`).join("")}
        ${xticks.map((d) => `<line class="cc-gridline" x1="${x(d)}" y1="${top}" x2="${x(d)}" y2="${bottom}"/><text x="${x(d)}" y="${bottom + 20}" text-anchor="middle">${d}°</text>`).join("")}
        <path d="${line}L${right} ${bottom}H${left}Z" fill="url(#cc-shade)"/>
        ${p.source === "max" && p.fixed === null ? `<path d="${path(alt)}" class="cc-alt" />` : ""}
        <path class="cc-main" d="${line}" />
        ${marker ? `<line class="cc-marker" x1="${tx}" x2="${tx}" y1="${top}" y2="${bottom}"/>` : ""}
        ${
          marker && dy !== null
            ? `<line class="cc-marker" x1="${left}" x2="${right}" y1="${dy}" y2="${dy}"/>
          <circle cx="${tx}" cy="${dy}" r="9" fill="var(--green)" opacity=".18"/>
          <circle cx="${tx}" cy="${dy}" r="4" fill="var(--green)"><title>${other ? "Maximum des demandes" : "Demande estimée"} · ${duty} %</title></circle>`
            : ""
        }
        ${p.fixed === null ? points.map(([t, d], i) => `<g data-point="${i}"><circle cx="${x(t)}" cy="${y(d)}" r="5" class="cc-node"/><circle cx="${x(t)}" cy="${y(d)}" r="12" fill="transparent"><title>${t} °C · ${d} %</title></circle></g>`).join("") : ""}`;
    };
    const showReadings = () => {
      if (!$("#cc-root-value")) return;
      const m = input(),
        metric = labels[channel.id][2];
      $("#cc-temp").textContent = display(m[activeSensor() + "_temp"], "°C");
      $("#cc-temp-label").textContent = sources[activeSensor()];
      $("#cc-live").textContent = rpm(channel);
      $("#cc-live").title = !metric ? "Sonde de cette prise non identifiée" : m.reasons?.[metric] || "";
      $("#cc-root-value").textContent = display(result?.duty, "%");
      const reason = $("#cc-reason");
      reason.classList.toggle("cc-alert", !!result?.fault);
      const missingKey = [
        activeSensor() + "_temp",
        ...(p.source === "max" ? ["cpu_temp", "gpu_temp"] : []),
        ...(channel.id.startsWith("kraken") ? ["liquid_temp", "pump_rpm", metric] : []),
      ].find((k) => !Number.isFinite(m[k]) && m.reasons?.[k]);
      const detail = missingKey && result?.fault === "missing" ? m.reasons[missingKey] : null;
      reason.textContent = result
        ? (detail || result.reason) + (result.fault ? " · aucune commande envoyée" : "")
        : "Calcul de la demande…";
      $$("[data-reading]").forEach((node) => {
        node.textContent = rpm(channels.find((c) => c.id === node.dataset.reading));
      });
      graph();
    };
    const evaluate = async () => {
      if (!alive() || !p || graphDrag !== null) return;
      const m = input(),
        now = Date.now(),
        ticket = ++seq;
      const age_ms = sim
        ? 0
        : Number.isFinite(m.timestamp) && m.timestamp <= now
          ? now - m.timestamp
          : null;
      const readings = { age_ms };
      for (const field of ["liquid_temp", "gpu_temp", "cpu_temp", "pump_rpm", "fan_rpm"])
        readings[field] = m[field] ?? null;
      try {
        const next = await api.call(sim ? "cooling.simulate" : "cooling.preview", {
          profile: p,
          sample: readings,
          state: mem,
          seconds: mem ? Math.max(0, Math.min(3600, (now - updated) / 1000)) : 1,
          fault: sim && fault ? fault : null,
        });
        if (!alive() || ticket !== seq) return;
        updated = now;
        result = next;
        mem = next.state;
      } catch (e) {
        if (!alive() || ticket !== seq) return;
        mem = null;
        result = { fault: "invalid", reason: e.message || String(e) };
      }
      showReadings();
    };
    window.coolingTick = (m) => {
      if (alive() && p) {
        sample = m || api.sample() || {};
        evaluate();
      }
    };
    const movePoint = (i, t, d) => {
      const points = p[branch];
      const prev = points[i - 1],
        next = points[i + 1];
      points[i] = [
        prev && next ? clamp(t, prev[0] + 1, next[0] - 1) : points[i][0],
        next ? clamp(d, prev?.[1] ?? channel.floor, next[1]) : 100,
      ];
      touch();
      graph();
    };
    const renderPoints = () => {
      const target = $("#cc-points");
      if (!target) return;
      const list = p[branch];
      if (p.fixed !== null) {
        target.innerHTML = `<label class="cc-fixed">Consigne fixe <input type="range" min="${channel.floor}" max="100" value="${p.fixed}"><output>${p.fixed} %</output></label>`;
        target.querySelector("input").oninput = (e) => {
          p.fixed = +e.target.value;
          target.querySelector("output").value = `${p.fixed} %`;
          touch();
          graph();
          evaluate();
        };
        return;
      }
      target.innerHTML = `<div class="cc-fields"><span><small>°C</small><small>%</small></span>${list
        .map(
          ([t, d], i) => `
        <span><input type="number" aria-label="Température du point ${i + 1}" data-t="${i}" value="${t}" ${i > 0 && i < list.length - 1 ? `min="${list[i - 1][0] + 1}" max="${list[i + 1][0] - 1}"` : "disabled"}>
        <input type="number" aria-label="Vitesse du point ${i + 1}" data-d="${i}" value="${d}" min="${list[i - 1]?.[1] ?? channel.floor}" max="${list[i + 1]?.[1] ?? 100}" ${i === list.length - 1 ? "disabled" : ""}>
        ${i > 0 && i < list.length - 1 ? `<button class="cc-remove" aria-label="Supprimer le point ${i + 1}" data-remove="${i}">×</button>` : ""}</span>`,
        )
        .join("")}</div>
        <button id="cc-plus" title="Insérer au milieu du plus grand intervalle" ${list.length >= 16 ? "disabled" : ""}>+ Point</button>`;
      target.querySelectorAll("input").forEach(
        (el) =>
          (el.onchange = () => {
            const i = Number(el.dataset.t ?? el.dataset.d);
            if (el.value !== "")
              movePoint(
                i,
                +target.querySelector(`[data-t="${i}"]`).value,
                +target.querySelector(`[data-d="${i}"]`).value,
              );
            syncFields();
            evaluate();
          }),
      );
      target.querySelectorAll("[data-remove]").forEach(
        (el) =>
          (el.onclick = () => {
            list.splice(+el.dataset.remove, 1);
            touch();
            renderPoints();
            graph();
            evaluate();
          }),
      );
      $("#cc-plus").onclick = () => {
        let largest = 1,
          index = 0;
        for (let i = 1; i < list.length; i++) {
          const gap = list[i][0] - list[i - 1][0];
          if (gap > largest) {
            largest = gap;
            index = i;
          }
        }
        if (!index || list.length >= 16) return;
        list.splice(
          index,
          0,
          [0, 1].map((n) => Math.round((list[index - 1][n] + list[index][n]) / 2)),
        );
        touch();
        renderPoints();
        graph();
        evaluate();
      };
    };
    const syncFields = () => {
      const pts = p[branch];
      pts.forEach(([t, d], i) => {
        const el = $(`[data-t="${i}"]`),
          duty = $(`[data-d="${i}"]`);
        if (!el || !duty) return;
        el.value = t;
        duty.value = d;
        if (pts[i - 1]) el.min = pts[i - 1][0] + 1;
        if (pts[i + 1]) el.max = pts[i + 1][0] - 1;
        duty.min = pts[i - 1]?.[1] ?? channel.floor;
        duty.max = pts[i + 1]?.[1] ?? 100;
      });
    };
    const bindGraph = () => {
      const svg = $("#cc-svg");
      svg.onpointerdown = (e) => {
        const target = e.target.closest("[data-point]");
        if (!target || e.button !== 0 || graphDrag !== null) return;
        graphDrag = { index: +target.dataset.point, id: e.pointerId };
        svg.setPointerCapture(e.pointerId);
        e.preventDefault();
      };
      svg.onpointermove = (e) => {
        if (!graphDrag || e.pointerId !== graphDrag.id) return;
        const pos = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
        const { temp, duty } = coords();
        movePoint(graphDrag.index, temp(pos.x), duty(pos.y));
        syncFields();
      };
      svg.onlostpointercapture =
        svg.onpointercancel =
        svg.onpointerup =
          (e) => {
            if (graphDrag?.id === e.pointerId) {
              graphDrag = null;
              evaluate();
            }
          };
    };
    const rerender = () => {
      remember();
      seq++;
      render();
    };
    const makePreset = async (name, source = p.source) => {
      if (name === "custom") {
        touch();
        evaluate();
        return;
      }
      const ticket = ++layoutSeq,
        next = await model(channel.id, name, source);
      if (!alive() || ticket !== layoutSeq) return;
      p = next;
      branch = "points";
      mem = result = null;
      preset = name;
      markDirty();
      rerender();
    };
    const readingLabel = () =>
      channel.id === "gpu" ? "Vitesse GPU" : sim ? "Vitesse simulée" : "Vitesse mesurée";
    const camCurve = () => {
      if (!channel.id.startsWith("kraken")) return null;
      const h = inv.cam?.history?.[channel.id === "kraken_fan" ? "fan" : "pump"];
      if (
        !Array.isArray(h?.points) ||
        h.points.length !== 17 ||
        !h.points.every(
          (row, i) =>
            Array.isArray(row) &&
            row.length === 2 &&
            row[0] === 20 + i * 5 &&
            Number.isInteger(row[1]) &&
            row[1] >= 0 &&
            row[1] <= 100 &&
            (i === 0 || row[1] >= h.points[i - 1][1]),
        )
      )
        return null;
      const points = h.points.slice(0, 7).map(([t, d]) => [t, t === 50 ? 100 : Math.max(channel.floor, d)]);
      return {
        raw: h,
        profile: {
          channel: channel.id,
          source: "liquid",
          points,
          gpu_points: [],
          fixed: null,
          smoothing: 0,
          hysteresis: 0,
          rise: 0,
          fall: 0,
        },
      };
    };
    const camDiff = (history) => {
      if (!history) return "";
      const oldPercent = (t) => {
        if (p.source !== "liquid") return "—";
        if (t === 50) return "100 %";
        if (p.fixed !== null) return p.fixed + " %";
        const i = p.points.findIndex((row) => row[0] >= t);
        if (i === 0) return p.points[0][1] + " %";
        const [x0, y0] = p.points[i - 1],
          [x1, y1] = p.points[i];
        return Math.round(y0 + ((y1 - y0) * (t - x0)) / (x1 - x0)) + " %";
      };
      return `<div class="cc-table"><table><thead><tr><th>Liquide</th><th>Éditeur</th><th>CAM</th><th>Proposition</th></tr></thead><tbody>${history.profile.points
        .map(
          ([t, d], i) =>
            `<tr><td>${t} °C</td><td>${oldPercent(t)}</td><td>${history.raw.points[i][1]} %</td><td>${d} %</td></tr>`,
        )
        .join("")}</tbody></table></div>`;
    };
    const camMarkup = (history) => {
      if (!history) return "";
      const date = new Date(history.raw.timestamp);
      return `<details class="cc-block cc-detail" id="cc-cam"><summary>Comparer avec CAM <small>Consigne historique</small></summary>
        <p>Journal CAM ${isNaN(date) ? "" : "du " + date.toLocaleString("fr-FR")}. La courbe active reste à vérifier. L’import choisit la sonde liquide et conserve le plancher du canal. Dès 50 °C, la proposition passe à 100 %.</p>
        <div id="cc-cam-diff">${camDiff(history)}</div>
        <p>Le délai de CAM${Number.isFinite(history.raw.hysteresis_s) ? " (" + history.raw.hysteresis_s + " s)" : ""} et les filtres logiciels ne sont pas repris. Les réglages du PC restent intacts.</p>
        <div class="cc-copy"><button id="cc-import">Charger dans l’éditeur</button><button id="cc-undo" ${beforeImport.has(channel.id) ? "" : "disabled"}>Annuler l’import</button></div></details>`;
    };
    const mappingMarkup = () => {
      const m = entries[channel.id]?.mapping || {},
        pump = ["kraken_pump", "aio"].includes(channel.id);
      const leads = board ? { rgb1: "RGB 12 V · 1", rgb2: "RGB 12 V · 2", argb: "ARGB 5 V · Gen 2" } : {};
      const lights = {
        "": "À attribuer",
        none: "Aucune LED",
        ...leads,
        ...(kraken ? { ring: "Kraken · anneau", logo: "Kraken · logo" } : {}),
        other: "Autre contrôleur",
      };
      const rpmSources = {
        "": "À vérifier",
        single: "Retour unique",
        shared: "Retour partagé",
        none: "Aucun retour",
        ...(kraken ? { kraken: "Kraken USB", repeat: "Copie des tr/min du Kraken" } : {}),
      };
      return `<details class="cc-block cc-detail" id="cc-map"><summary>Identifier ${pump ? "cette pompe" : "ce ventilateur"} <small>${esc(labels[channel.id][1])}</small></summary>
        <p>Indique ce que tu as pu vérifier sur le câblage. Les prises décrivent des canaux possibles. Un répartiteur peut regrouper plusieurs moteurs sur une seule commande.</p>
        <div class="cc-form">
        <label>Position ou groupe<input data-map="name" maxlength="32" value="${esc(m.name)}" placeholder="${esc(labels[channel.id][0])}"></label>
        <label>Branchement moteur<select data-map="motor">${options({ "": "À vérifier", direct: "Direct sur ce canal", split: "Répartiteur", hub: "Hub en miroir", empty: "Prise libre" }, m.motor)}</select></label>
        <label>Mode électrique<select data-map="mode">${options(channel.id.startsWith("kraken") ? { pwm: "PWM du Kraken" } : channel.id === "gpu" ? { gpu: "Gestion par le GPU" } : { "": "À vérifier", pwm: "PWM", dc: "DC" }, m.mode)}</select></label>
        <label>Retour tr/min<select data-map="tach">${options(rpmSources, m.tach)}</select></label>
        <label>Contrôleur LED<select data-map="light">${options(lights, m.light)}</select></label>
        <label>Nombre de LED<input data-map="count" type="number" min="1" max="500" placeholder="Inconnu" value="${esc(m.count)}"></label>
        </div><p>${pump ? "Une pompe ne doit jamais être identifiée par une variation de vitesse." : "Test moteur indisponible sans identification du canal et reprise automatique démontrée."} ${board ? "CPU_FAN et CPU_OPT partagent leur commande." : ""}</p>
        </details>`;
    };
    const planMarkup =
      () => `<details class="cc-block cc-detail" id="cc-kraken"><summary>Courbes embarquées du Kraken <small>Plan de vérification</small></summary>
      <p>Pompe et radiateur partagent la même échelle de température. Choisis « Liquide » sur les deux canaux et mets les quatre filtres à zéro. Un canal encore vide utilise le modèle Équilibré pour l’aperçu.</p>
      <button id="cc-plan">Calculer la paire de courbes</button><div id="cc-rows"></div></details>`;
    const render = () => {
      if (!alive()) return;
      graphDrag = null;
      const dual = p.source === "max",
        floor = channel.floor;
      const cam = inv.cam?.cooling?.[channel.id === "kraken_fan" ? "fan" : "pump"];
      const pairing = channel.id.startsWith("kraken"),
        read = labels[channel.id][2];
      const history = camCurve();
      const canCopy = channels.filter((c) => c.id !== channel.id && c.floor === floor);
      root.innerHTML = `
      <div class="cc-top">
       <div class="cc-mode"><button id="cc-real" aria-pressed="${!sim}">Mesures du PC</button><button id="cc-sim" aria-pressed="${sim}">Simulateur</button></div>
       <span class="cc-tag${sim ? " cc-alert" : ""}">${sim ? "Données simulées" : "Aperçu sans écriture"}</span>
       <button id="cc-save" ${dirty ? "" : "disabled"}>${dirty ? "Enregistrer les réglages" : "Réglages locaux"}</button>
      </div>
      ${
        sim
          ? `<div class="cc-block cc-demo">${["cpu", "gpu", "liquid"].map((s) => `<label>${sources[s]} <output>${demo[s + "_temp"]} °C</output><input type="range" aria-label="${sources[s]} simulé" min="20" max="${s === "liquid" ? 60 : 100}" value="${demo[s + "_temp"]}" data-demo="${s}_temp"></label>`).join("")}
          <label>Incident<select id="cc-fault">${options(faults, fault)}</select></label></div>`
          : ""
      }
      <div class="cc-columns"><section class="cc-rail cc-block">
      <div class="cc-kicker">Canaux</div>
      <div class="cc-rail-list">${channels.map((c) => `<button aria-pressed="${c === channel}" data-cc-channel="${c.id}">${icon(c.id)}<span><b>${esc(name(c))}</b><small>${esc(labels[c.id][1])}</small>${labels[c.id][2] ? `<small data-reading="${c.id}">${rpm(c)}</small>` : ""}</span></button>`).join("")}</div></section>
      <div class="cc-stack">
      <section class="cc-block cc-editor">
        <div class="cc-title"><div><h3>${esc(name(channel))}</h3><span id="cc-method"></span></div>
        <label class="cc-select">Sonde<select id="cc-sensor" title="Changer de sonde reconstruit les points du modèle sélectionné">${options(sources, p.source)}</select></label></div>
        <div id="cc-presets" class="cc-mode">${Object.entries(presets)
          .map(([v, label]) => `<button value="${v}" aria-pressed="${preset === v}">${label}</button>`)
          .join("")}</div>
        <div class="cc-metrics"><span><small id="cc-temp-label">${sources[activeSensor()]}</small><b id="cc-temp">—</b></span>
        <span><small>Demande estimée</small><b id="cc-root-value">—</b></span>
        <span><small>${readingLabel()}</small><b id="cc-live" title="${read ? "" : "Retour tr/min à identifier"}">—</b></span>
        </div>
        <div id="cc-reason" role="status"></div>
        <div class="cc-graph-head">
          ${dual ? `<div class="cc-mode"><button data-cc-branch="points" aria-pressed="${branch === "points"}">CPU</button><button data-cc-branch="gpu_points" aria-pressed="${branch === "gpu_points"}">GPU</button></div>` : `<span>${floor} à 100 % · ${sources[p.source]}</span>`}
          <label class="cc-check"><input id="cc-fixed" type="checkbox" ${p.fixed !== null ? "checked" : ""}> Vitesse fixe</label></div>
        <svg id="cc-svg" role="img" aria-label="Courbe de vitesse en fonction de la température. Ajuste les points au pointeur ou utilise les champs chiffrés sous le graphique."></svg>
        <div id="cc-points"></div>
        <p class="cc-foot">${dual ? "Les pointillés montrent l’autre sonde. " : ""}Plancher d’aperçu de ${floor} %. La protection prévaut sur la courbe et le mode fixe.</p>
      </section>
      <details class="cc-block cc-detail"><summary>Réponse et temporisation <small>Filtres logiciels</small></summary>
        <div class="cc-form">${[
          ["smoothing", "Lissage (s)", 30],
          ["hysteresis", "Hystérésis (%)", 10],
          ["rise", "Montée (s)", 5],
          ["fall", "Descente (s)", 60],
        ]
          .map(
            ([k, l, max]) =>
              `<label>${l}<input data-filter="${k}" type="number" min="0" max="${max}" value="${p[k]}"></label>`,
          )
          .join("")}</div>
        <p>La protection passe en priorité dès 50 °C pour le liquide ou 85 °C pour le CPU ou le GPU. Ces seuils servent au simulateur.</p>
        ${canCopy.length ? `<div class="cc-copy"><label>Copier la courbe vers <select id="cc-copy-target">${options(Object.fromEntries(canCopy.map((c) => [c.id, name(c)])))}</select></label><button id="cc-copy">Copier</button></div>` : ""}
      </details>
      ${mappingMarkup()}
      ${camMarkup(history)}
      ${pairing ? planMarkup() : ""}
      <div class="cc-block cc-note"><b>Commande d’origine conservée</b>
      <p>${esc(channel.blocked)} ${read ? "" : "Le retour de vitesse de cette prise reste à identifier."}</p>
      ${pairing && cam ? `<p>Profil enregistré dans CAM · ${esc(cam.mode || "À vérifier")} / ${esc(cam.source || "À vérifier")} · courbe exacte à vérifier.</p>` : ""}
      </div></div></div>`;
      $("#cc-real").onclick = () => {
        sim = false;
        fault = "";
        mem = result = null;
        sample = api.sample() || {};
        rerender();
      };
      $("#cc-sim").onclick = () => {
        sim = true;
        mem = result = null;
        rerender();
      };
      $$("[data-demo]").forEach(
        (el) =>
          (el.oninput = () => {
            demo[el.dataset.demo] = +el.value;
            el.parentElement.querySelector("output").value = `${el.value} °C`;
            evaluate();
          }),
      );
      if (sim)
        $("#cc-fault").onchange = (e) => {
          fault = e.target.value;
          mem = null;
          evaluate();
        };
      $$("[data-cc-channel]").forEach(
        (el) =>
          (el.onclick = guard(async () => {
            if (!busy) await switchChannel(channels.find((c) => c.id === el.dataset.ccChannel));
          })),
      );
      $$("#cc-presets button").forEach((el) => (el.onclick = guard(() => makePreset(el.value))));
      $("#cc-sensor").onchange = guard((e) =>
        makePreset(preset === "custom" ? "balanced" : preset, e.target.value),
      );
      $$("[data-cc-branch]").forEach(
        (el) =>
          (el.onclick = () => {
            branch = el.dataset.ccBranch;
            $$("[data-cc-branch]").forEach((b) => b.setAttribute("aria-pressed", String(el === b)));
            renderPoints();
            showReadings();
          }),
      );
      $("#cc-fixed").onchange = (e) => {
        p.fixed = e.target.checked ? Math.max(floor, 70) : null;
        touch();
        renderPoints();
        showReadings();
        evaluate();
      };
      $$("[data-filter]").forEach(
        (el) =>
          (el.onchange = () => {
            el.value = p[el.dataset.filter] = clamp(el.value, 0, +el.max);
            touch();
            evaluate();
          }),
      );
      $$("[data-map]").forEach(
        (el) =>
          (el.oninput = () => {
            remember();
            const m = entries[channel.id].mapping;
            m[el.dataset.map] = el.dataset.map === "count" && el.value ? clamp(el.value, 1, 500) : el.value;
            if (el.dataset.map === "name") {
              $(".cc-title h3").textContent = name(channel);
              $(".cc-rail-list [aria-pressed=true] b").textContent = name(channel);
            }
            markDirty();
          }),
      );
      if ($("#cc-copy"))
        $("#cc-copy").onclick = guard(async () => {
          const target = $("#cc-copy-target").value;
          const { profile } = await validate({ ...p, channel: target });
          entries[target] = { profile, preset, mapping: entries[target]?.mapping || {} };
          markDirty();
          api.toast("Copie préparée. Enregistre pour la conserver.");
        });
      if (history) {
        $("#cc-import").onclick = guard(async () => {
          const current = channel,
            candidate = await validate(history.profile);
          if (!alive() || channel !== current) return;
          if (!beforeImport.has(channel.id))
            beforeImport.set(channel.id, { profile: structuredClone(p), preset });
          p = candidate.profile;
          preset = "custom";
          branch = "points";
          mem = result = null;
          markDirty();
          rerender();
          $("#cc-cam").open = true;
          api.toast("Proposition chargée dans l’éditeur. Aucun changement sur le Kraken.");
        });
        $("#cc-undo").onclick = () => {
          const last = beforeImport.get(channel.id);
          if (!last) return;
          p = last.profile;
          preset = last.preset;
          beforeImport.delete(channel.id);
          branch = "points";
          mem = result = null;
          markDirty();
          rerender();
          $("#cc-cam").open = true;
        };
      }
      if ($("#cc-plan"))
        $("#cc-plan").onclick = guard(async () => {
          remember();
          const el = $("#cc-rows");
          const curve = (id) => entries[id]?.profile ?? model(id);
          try {
            const plan = await api.call("cooling.kraken_plan", {
              fan: await curve("kraken_fan"),
              pump: await curve("kraken_pump"),
            });
            el.innerHTML = `<div class="cc-table"><table><thead><tr><th>Liquide</th><th>Ventilation</th><th>Pompe</th></tr></thead><tbody>${plan.rows.map(([t, f, p]) => `<tr><td>${t} °C</td><td>${f} %</td><td>${p} %</td></tr>`).join("")}</tbody></table></div>`;
          } catch (e) {
            el.textContent = e.message || String(e);
          }
        });
      $("#cc-save").onclick = guard(async () => {
        if (busy) return;
        busy = true;
        remember();
        try {
          const settings = api.getSettings(),
            old = settings.cooling;
          const snapshot = structuredClone(entries),
            selected = channel.id;
          for (const [id, entry] of Object.entries(snapshot)) {
            if (!available().includes(id)) continue;
            const checked = await validate(entry.profile);
            if (checked.profile.channel !== id) throw Error("Affectation de canal incompatible.");
          }
          if (!alive()) return;
          settings.cooling = { version: 1, selected, channels: snapshot };
          try {
            await api.save();
          } catch (e) {
            settings.cooling = old;
            throw e;
          }
          remember();
          if (JSON.stringify(snapshot) === JSON.stringify(entries)) {
            dirty = false;
            if (alive()) {
              $("#cc-save").textContent = "Réglages enregistrés";
              $("#cc-save").disabled = true;
            }
          }
          api.toast("Réglages enregistrés localement. Commande d’origine conservée.");
        } finally {
          busy = false;
        }
      });
      updateMethod();
      renderPoints();
      bindGraph();
      showReadings();
      evaluate();
    };
    const resize = new ResizeObserver(() => {
      if (alive()) {
        if (p) graph();
      } else resize.disconnect();
    });
    resize.observe(root);
    try {
      await switchChannel(channel);
    } catch (e) {
      if (alive()) root.textContent = `Impossible de charger la courbe. ${e.message || e}`;
    }
  };
})();
