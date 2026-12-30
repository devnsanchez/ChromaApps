(() => {
  "use strict";
  const metrics = [
    ["gpu_temp", "Température GPU", "°C", "Thermometer"],
    ["cpu_temp", "Température CPU", "°C", "Thermometer"],
    ["liquid_temp", "Liquide du Kraken", "°C", "Droplets"],
    ["pump_rpm", "Pompe du Kraken", "tr/min", "Gauge"],
    ["fan_rpm", "Ventilateurs du Kraken", "tr/min", "Fan"],
    ["cha1_rpm", "Boîtier · CHA_FAN1", "tr/min", "Fan"],
    ["cha2_rpm", "Boîtier · CHA_FAN2", "tr/min", "Fan"],
    ["cha3_rpm", "Boîtier · CHA_FAN3", "tr/min", "Fan"],
    ["cpu_rpm", "Ventilateur CPU", "tr/min", "Fan"],
    ["cpu_opt_rpm", "Ventilateur CPU OPT", "tr/min", "Fan"],
    ["aio_rpm", "Pompe · AIO_PUMP", "tr/min", "Gauge"],
    ["gpu_fan", "Consigne ventilateur GPU", "%", "Wind"],
    ["cpu_load", "Charge CPU", "%", "Microchip"],
    ["gpu_load", "Charge GPU", "%", "Activity"],
    ["ram_load", "Occupation de la RAM", "%", "HardDrive"],
    ["ram_used", "Mémoire utilisée", "Gio", "HardDrive"],
    ["gpu_power", "Consommation GPU", "W", "Bolt"],
    ["cpu_clock", "Fréquence CPU", "MHz", "Gauge"],
    ["gpu_clock", "Fréquence GPU", "MHz", "Gauge"],
    ["gpu_memory_clock", "Fréquence mémoire GPU", "MHz", "Gauge"],
    ["gpu_memory_load", "Activité mémoire GPU", "%", "Activity"],
  ];
  const byKey = new Map(metrics.map((m) => [m[0], m]));
  const boardKeys = new Set(["cpu_temp", "cpu_rpm", "cpu_opt_rpm", "cha1_rpm", "cha2_rpm", "cha3_rpm", "aio_rpm"]);
  const finite = Number.isFinite;
  const validTime = (stamp) => finite(stamp) && stamp > 0 && stamp < 8.64e15;
  const number = new Intl.NumberFormat("fr-FR", { maximumFractionDigits: 1 });
  const time = new Intl.DateTimeFormat("fr-FR", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const fmt = (v, unit = "") => (finite(v) ? `${number.format(v)}${unit ? " " + unit : ""}` : "—");
  const stats = new Map(),
    pending = new Map(),
    breaches = new Map(),
    events = [];
  let key = "gpu_temp",
    initialChoice = true,
    minutes = 5,
    panel,
    graph,
    lastAlertStamp,
    selectedTime = null,
    lastStamp = 0,
    authorizing = false,
    waitingForSample,
    refreshedBattery;
  const nodes = new Map(), cells = new Map();
  const find = (id) => nodes.get(id);
  const setText = (node, text) => {
    if (node.textContent !== text) node.textContent = text;
  };
  const css = `
    .rcm{container-type:inline-size}
    .rcm .overview{display:grid;grid-template-columns:minmax(0,1fr) clamp(215px,24%,330px);gap:14px}
    .rcm .chart{position:relative;min-height:140px;height:clamp(140px,19vh,230px);margin:0 6px 0 46px;cursor:crosshair;outline-offset:7px}
    .rcm .chart svg{width:100%;height:100%;overflow:visible}
    .rcm .chart .end-dot{position:absolute;right:-4px;border-radius:50%;width:8px;height:8px;background:var(--accent);box-shadow:0 0 0 5px var(--soft);transform:translateY(-50%)}
    .rcm .chart [hidden]{display:none}
    .rcm .chart .trace{stroke:var(--accent)}
    .rcm .chart .threshold{stroke:var(--amber)}
    .rcm .chart .grid-lines{stroke:var(--line)}
    .rcm .chart .tick,.rcm .chart .stamp,.rcm .figure{font-variant-numeric:tabular-nums}
    .rcm .chart .probe{max-width:96%;overflow:hidden;text-overflow:ellipsis}
    .rcm #rcm-current{font-size:clamp(24px,3cqi,36px);line-height:1.15;letter-spacing:-.02em}
    .rcm #rcm-access[hidden],.rcm #rcm-auto[hidden]{display:none}
    .rcm .cell.on{box-shadow:inset 3px 0 var(--accent)}
    .rcm .cell .figure.warn::before{content:"!";display:inline-grid;place-items:center;width:16px;height:16px;border:1px solid currentColor;border-radius:50%;margin-right:5px;font:bold 11px/1 sans-serif}
    .rcm .cell .limit{max-width:100%}
    .rcm .cell .limit span{overflow:hidden;text-overflow:ellipsis}
    @media(forced-colors:active){.rcm .cell.on{outline:2px solid Highlight;outline-offset:-2px}.rcm .chart .trace{stroke:CanvasText}.rcm .chart .threshold{stroke:LinkText}.rcm .chart .grid-lines{stroke:GrayText}}
    .rcm .tick{position:absolute;right:calc(100% + 10px);transform:translateY(-50%);white-space:nowrap}
    .rcm .stamp{position:absolute;top:calc(100% + 7px);transform:translateX(-50%)}
    .rcm .tick,.rcm .stamp{font-size:11px;color:var(--muted)}
    .rcm .chart .cursor{position:absolute;top:0;bottom:0;border-left:1px dashed var(--muted);pointer-events:none}
    .rcm .chart .probe{position:absolute;top:8%;white-space:nowrap;transform:translateX(-50%);background:var(--text);color:var(--bg);border-radius:7px;padding:5px 9px;font-size:12px;pointer-events:none}
    .rcm .empty{position:absolute;inset:0;display:grid;place-items:center}
    .rcm .empty p{color:var(--muted);font-size:13px;background:var(--panel);padding:10px;text-align:center;max-width:330px}
    .rcm .battery{display:flex;gap:3px;height:14px}
    .rcm .battery>i{flex:1;background:var(--line);border-radius:2px;overflow:hidden}
    .rcm .battery b{display:block;height:100%;background:var(--green)}
    .rcm .cell{display:grid;align-items:center;grid-template-columns:minmax(190px,2fr) minmax(75px,1fr) repeat(3,minmax(78px,1fr)) 100px;gap:10px;padding:9px 16px;text-align:right}
    .rcm .cell+.cell{border-top:1px solid var(--line)}
    .rcm .cell>button:first-child{white-space:normal;text-align:left;justify-content:flex-start;background:none;padding:0;border:0}
    .rcm .cell [data-choose]:hover{color:var(--accent)}
    .rcm .cell svg:not(.icon){height:28px;width:100%;overflow:visible}
    .rcm .cell .limit{justify-self:end}
    .rcm .cell .figure{white-space:nowrap}
    .rcm .cell .figure small{font-size:11px}
    .rcm .on{background:var(--soft)}
    .rcm .cell.on .icon,.rcm .cell.on [data-choose]{color:var(--accent)}
    .rcm .alarm-note{max-height:86px;overflow:auto;display:grid;gap:6px;line-height:1.4;font-size:13px}
    .rcm dialog input[type=number]{width:100%}
    @container(max-width:850px){.rcm .overview{grid-template-columns:1fr}.rcm .side{display:grid;grid-template-columns:1fr 1fr}.rcm .cell{grid-template-columns:minmax(145px,2fr) repeat(3,minmax(70px,1fr)) 95px;gap:6px;padding:8px 11px}.rcm .trend{display:none}}
    @container(max-width:605px){.rcm .cell{grid-template-columns:minmax(0,2fr) minmax(90px,1fr) 88px}.rcm .range{display:none}.rcm .side{grid-template-columns:1fr}.rcm .chart .stamp.middle{display:none}.rcm .cell .icon:first-child{display:none}}
    @container(max-width:440px){.rcm .cell{grid-template-columns:minmax(0,1fr) 96px;row-gap:0}.rcm .cell.muted.sm{display:none}.rcm .cell [data-choose]{grid-column:1/-1}.rcm .cell .figure{text-align:left}.rcm .chart{margin-left:40px}.rcm .chart .stamp:not(.edge){display:none}}
  `;
  // Track session extrema separately from the sliding window used for plotting.
  function remember(s) {
    if (!validTime(s?.timestamp) || s.timestamp === lastStamp) return;
    lastStamp = s.timestamp;
    for (const [k] of metrics) {
      let v = s[k];
      if (!finite(v)) continue;
      const prev = stats.get(k);
      stats.set(k, {
        min: Math.min(prev?.min ?? v, v),
        max: Math.max(prev?.max ?? v, v),
        last: s.timestamp,
      });
    }
  }
  function limit(k, api) {
    let v = api.getSettings()?.monitorAlerts?.[k];
    return v && finite(v.value) && v.value >= 0 && v.value <= 1e6 && ["low", "high"].includes(v.direction)
      ? v
      : null;
  }
  function alertTick(s, api) {
    // A repeated delivery of the same acquisition is not a second reading.
    if (validTime(s.timestamp) && s.timestamp === lastAlertStamp) return;
    lastAlertStamp = s.timestamp;
    for (const [k, name, unit] of metrics) {
      const config = limit(k, api);
      if (!config) {
        pending.delete(k);
        breaches.delete(k);
        continue;
      }
      const v = s[k],
        missing = !finite(v) || !validTime(s.timestamp) || Date.now() - s.timestamp > 10000;
      let state = missing
        ? "lost"
        : (config.direction === "low" ? v <= config.value : v >= config.value)
          ? "crossed"
          : null;
      if (!state) {
        pending.delete(k);
        breaches.delete(k);
        continue;
      }
      if (pending.get(k) !== state) {
        pending.set(k, state);
        continue;
      }
      if (breaches.get(k)?.state === state) continue;
      const message = missing
        ? `${name} · mesure indisponible`
        : `${name} · ${fmt(v, unit)} ${config.direction === "low" ? "≤" : "≥"} ${fmt(config.value, unit)}`;
      const event = { message, state, at: time.format(Date.now()) };
      breaches.set(k, event);
      events.unshift(event);
      events.splice(30);
      api.toast(message);
    }
  }
  function settingsDialog(k, api) {
    const dialog = find("dialog"),
      current = limit(k, api),
      [, name, unit] = byKey.get(k);
    const low = current ? current.direction === "low" : k.endsWith("_rpm");
    dialog.innerHTML = `<form class="stack">
      <h2>${name}</h2><p class="muted">L’alerte s’affiche dans Chroma après deux relevés consécutifs hors seuil ou indisponibles. Elle laisse le refroidissement inchangé.</p>
      <label class="stack" style="gap:6px">M’avertir si la mesure atteint
        <select name="direction"><option value="high">Le seuil ou plus</option><option value="low" ${low ? "selected" : ""}>Le seuil ou moins</option></select>
      </label>
      <label class="stack" style="gap:6px">Seuil en ${unit}
        <input type="number" step="any" name="value" min="0" max="1000000" required value="${current?.value ?? ""}" autofocus>
      </label>
      <div class="actions">
        ${current ? '<button type="button" class="flat" data-disable>Désactiver</button>' : ""}
        <button type="button" data-cancel>Annuler</button><button class="primary" type="submit">Enregistrer</button>
      </div></form>`;
    const form = dialog.querySelector("form");
    const set = async (value) => {
      const settings = api.getSettings(),
        old = settings.monitorAlerts;
      const next = { ...old };
      if (value) next[k] = value;
      else delete next[k];
      settings.monitorAlerts = next;
      try {
        await api.save();
        pending.delete(k);
        breaches.delete(k);
        dialog.close();
        update(api);
      } catch (e) {
        settings.monitorAlerts = old;
        api.toast("Impossible d’enregistrer cette alerte.");
      }
    };
    form.onsubmit = (e) => {
      e.preventDefault();
      set({ value: form.elements.value.valueAsNumber, direction: form.elements.direction.value });
    };
    form.querySelector("[data-cancel]").onclick = () => dialog.close();
    if (current) form.querySelector("[data-disable]").onclick = () => set(null);
    dialog.showModal();
  }
  function readings(api) {
    return (api.history() || []).filter(
      (s) => validTime(s?.timestamp),
    );
  }
  function chartData(api) {
    const all = readings(api);
    const end = all.at(-1)?.timestamp ?? Date.now();
    // After a wall-clock correction, keep the current chronological segment.
    let first = all.length - 1;
    while (first > 0 && all[first - 1].timestamp >= end - minutes * 60000 &&
        all[first - 1].timestamp <= all[first].timestamp) first--;
    const rows = all.slice(Math.max(first, 0));
    return { rows, start: Math.min(rows[0]?.timestamp ?? end, end - 15000), end };
  }
  function series(rows, k, xs, y) {
    let d = "",
      prior = null;
    for (let i = 0; i < rows.length; i++) {
      const s = rows[i], v = s[k];
      if (!finite(v)) {
        prior = null;
        continue;
      }
      const connected = prior !== null && s.timestamp - prior <= 10000;
      d += `${connected ? "L" : "M"}${xs[i]} ${y(v).toFixed(2)}${connected ? "" : "l0 0"}`;
      prior = s.timestamp;
    }
    return d;
  }
  function bounds(rows, k) {
    let low = Infinity, high = -Infinity;
    for (const row of rows) {
      const v = row[k];
      if (!finite(v)) continue;
      if (v < low) low = v;
      if (v > high) high = v;
    }
    return { low, high, available: low <= high };
  }
  function trend(rows, k, xs) {
    const { low, high, available } = bounds(rows, k);
    if (!available) return "";
    return series(rows, k, xs, (v) => high === low ? 14 : 25 - (22 * (v - low)) / (high - low));
  }
  function cursor(data) {
    if (!finite(selectedTime) || !data?.rows.length) {
      graph.probe.hidden = graph.cursor.hidden = true;
      return;
    }
    const { rows, start, end } = data;
    const row = rows.reduce((best, s) =>
      Math.abs(s.timestamp - selectedTime) < Math.abs(best.timestamp - selectedTime) ? s : best,
    );
    const pct = ((row.timestamp - start) / (end - start)) * 100;
    graph.probe.hidden = graph.cursor.hidden = false;
    graph.cursor.style.left = `${pct}%`;
    graph.probe.style.left = `${Math.min(78, Math.max(22, pct))}%`;
    setText(graph.probe, `${time.format(row.timestamp)} · ${fmt(row[key], byKey.get(key)[2])}`);
  }
  const horizontal = [0, 40, 80, 120, 160];
  const ticks = [0, 0.25, 0.5, 0.75, 1];
  function prepareChart(chart) {
    chart.innerHTML = `<svg viewBox="0 0 1000 160" preserveAspectRatio="none" aria-hidden="true">
      <path class="grid-lines" d="${horizontal.map((n) => `M0 ${n}h1000`).join("")} ${ticks.map((n) => `M${1000 * n} 0v160`).join("")}" fill="none" vector-effect="non-scaling-stroke"/>
      <path class="threshold" stroke-dasharray="5 6" vector-effect="non-scaling-stroke"/>
      <path class="trace" fill="none" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>
      </svg>
      ${horizontal.map((n) => `<span class="tick" style="top:${n / 1.6}%"></span>`).join("")}
      ${ticks.map((n, i) => `<span class="stamp ${i % 2 ? "middle" : n === 0 || n === 1 ? "edge" : ""}" style="left:${n * 100}%;${n === 1 ? "transform:translateX(-100%)" : n === 0 ? "transform:none" : ""}"></span>`).join("")}
      <span class="end-dot"></span>
      <div class="empty"><p></p></div>
      <span class="cursor" hidden></span><span class="probe" role="status" hidden></span>`;
    const get = (name) => chart.querySelector("." + name);
    return {
      trace: get("trace"), threshold: get("threshold"), dot: get("end-dot"),
      empty: get("empty"), probe: get("probe"), cursor: get("cursor"),
      ticks: chart.querySelectorAll(".tick"), stamps: chart.querySelectorAll(".stamp"),
    };
  }
  function needsAccess(sample) {
    return boardKeys.has(key) && !finite(sample?.[key]) && sample?.board_access_required === true;
  }
  function canAuthorize(sample, api) {
    if (api.sensorPreview?.()) return false;
    const session = sample?.cooling_control;
    return needsAccess(sample) && !session?.elevated && !session?.active?.length &&
      !window.chromaSmoke && !window.coolingBusy?.() && !authorizing && sample !== waitingForSample;
  }
  function requestAccess(api, automatic = false) {
    const allowed = () => {
      const sample = api.sample();
      return canAuthorize(sample, api) && (!automatic || sample.board_auto_available === true);
    };
    if (!allowed()) return;
    const details = automatic
      ? "<p>Windows te demandera une seule autorisation pour installer le service local <strong>RustCore Chroma - Lecture des sondes CPU</strong>. Chroma pourra ensuite lire la température CPU et les vitesses de la carte mère à chaque lancement.</p>" +
        "<p>Le service démarre à la demande et s’arrête après 20 secondes sans demande. Il ne commande aucun ventilateur.</p>" +
        "<p>Tu peux le supprimer dans les paramètres Windows, sous Applications installées.</p>"
      : "<p>Windows va demander l’autorisation d’ouvrir le moteur de refroidissement pour cette session. Chroma pourra lire la température CPU et les vitesses de la carte mère.</p>" +
        "<p>Aucune courbe ne sera appliquée. Tu peux fermer cet accès dans Refroidissement → Terminer la session.</p>";
    api.dialog(automatic ? "Activer la lecture automatique ?" : "Autoriser la lecture des sondes ?", details,
      automatic ? "Installer" : "Autoriser", async () => {
        if (!allowed()) return;
        authorizing = true;
        try {
          if (automatic) {
            const setup = await api.call("sensors_setup.install", { confirm: true });
            if (setup?.ok !== true || setup.installed !== true)
              throw Error(setup?.message || "Installation du service de lecture non confirmée.");
            waitingForSample = api.sample();
            api.toast("Lecture automatique activée. En attente du prochain relevé.");
            return;
          }
          const result = await api.call("cooling.connect", { confirm: true });
          if (!result?.connected || !result.elevated) throw Error("Accès aux sondes indisponible.");
          // Only a regular telemetry tick may append a point or trigger an alert.
          waitingForSample = api.sample();
          const value = result.sample?.[key];
          api.toast(finite(value)
            ? `${byKey.get(key)[1]} · ${fmt(value, byKey.get(key)[2])}`
            : result.sample?.reasons?.[key] || "Accès ouvert. En attente de la première mesure.");
        } finally {
          authorizing = false;
          update(api);
        }
      });
  }
  function drawChart(api, data) {
    graph.data = data;
    const { rows, start, end } = data,
      chart = find("chart"),
      [, name, unit] = byKey.get(key);
    const { low, high, available } = bounds(rows, key),
      flag = limit(key, api);
    const sample = api.sample();
    const access = find("access"), auto = find("auto");
    access.hidden = !canAuthorize(sample, api);
    auto.hidden = access.hidden || sample.board_auto_available !== true;
    if (!access.hidden) {
      access.classList.toggle("primary", auto.hidden);
      setText(find("access-label"), auto.hidden ? "Autoriser la lecture" : "Pour cette session");
    }
    setText(find("current"), fmt(sample?.[key], unit));
    setText(find("bounds"), available
      ? `Min. ${fmt(low, unit)}   ·   Max. ${fmt(high, unit)}`
      : "");
    const norm = available ? [low, high] : [0, 1];
    if (flag && available) norm.push(flag.value);
    const min = Math.min(...norm),
      max = Math.max(...norm);
    const interval = Math.max(1, Math.ceil((max - min) / 4));
    const base = min < 0 ? Math.floor(min - interval / 2) : Math.max(0, Math.floor(min - interval / 2));
    const top = Math.max(base + 4 * interval, Math.ceil(max + interval * 0.5));
    const xs = rows.map((s) => (((s.timestamp - start) / (end - start)) * 1000).toFixed(2)),
      y = (v) => (160 * (top - v)) / (top - base);
    const d = series(rows, key, xs, y),
      last = rows.at(-1);
    if (graph.trace.getAttribute("d") !== d) graph.trace.setAttribute("d", d);
    const threshold = flag && available ? `M0 ${y(flag.value)}H1000` : "";
    if (graph.threshold.getAttribute("d") !== threshold) graph.threshold.setAttribute("d", threshold);
    graph.ticks.forEach((node, i) => {
      if (node.hidden === available) node.hidden = !available;
      if (available) setText(node, fmt(top - ((top - base) * horizontal[i]) / 160));
    });
    graph.stamps.forEach((node, i) => {
      if (node.hidden !== (rows.length < 2)) node.hidden = rows.length < 2;
      if (rows.length > 1) setText(node, time.format(start + (end - start) * ticks[i]));
    });
    const hasLast = finite(last?.[key]);
    if (graph.dot.hidden === hasLast) graph.dot.hidden = !hasLast;
    if (hasLast) graph.dot.style.top = `${y(last[key]) / 1.6}%`;
    if (graph.empty.hidden !== available) graph.empty.hidden = available;
    if (!available) {
      let reason = sample?.reasons?.[key] || "En attente du premier relevé.";
      if (needsAccess(sample)) {
        if (sample.cooling_control?.active?.length)
          reason = "Un réglage de ventilation est actif. Libère les canaux dans Refroidissement avant de demander l’accès.";
        else if (authorizing || sample === waitingForSample)
          reason = "En attente du prochain relevé…";
        else if (api.sensorPreview?.())
          reason = "Lecture automatique indisponible. Chroma réessaie au prochain relevé. Pour ouvrir l’accès temporaire, choisis « LED et refroidissement ».";
        else if (!auto.hidden)
          reason = "Active la lecture automatique pour retrouver ces mesures à chaque lancement de Chroma.";
        else if (sample.board_auto_error)
          reason = sample.board_auto_error;
        else if (!access.hidden)
          reason = "Windows demande ton autorisation pour lire les sondes de la carte mère.";
      }
      setText(graph.empty.firstElementChild, reason);
    }
    chart.setAttribute(
      "aria-label",
      `${name}, ${fmt(last?.[key], unit)}. ${find("bounds").textContent}. Utiliser les flèches pour parcourir les mesures.`,
    );
    if (finite(selectedTime)) cursor(data);
  }
  function update(api) {
    if (!panel?.isConnected) return;
    const sample = api.sample() || {},
      data = chartData(api),
      { rows, start, end } = data;
    if (initialChoice) {
      const available = sample.board_automatic && finite(sample.cpu_temp)
        ? byKey.get("cpu_temp")
        : metrics.find(([k]) => finite(sample[k]));
      if (available) {
        key = available[0];
        initialChoice = false;
      }
    }
    const age = validTime(sample.timestamp)
      ? Math.max(0, Math.round((Date.now() - sample.timestamp) / 1000))
      : null;
    find("when").textContent =
      age === null
        ? "En attente"
        : `Relevé à ${time.format(sample.timestamp)}${age >= 10 ? ` · ancien de ${age} s` : ""}`;
    find("when").classList.toggle("warn", age >= 10);
    find("export").disabled = !rows.length;
    find("metric").value = key;
    drawChart(api, data);
    const liveBattery = api.razer();
    if (refreshedBattery && liveBattery !== refreshedBattery.source) refreshedBattery = null;
    const razer = refreshedBattery?.reading || liveBattery || {},
      level = razer.battery;
    const valid = finite(level) && level >= 0 && level <= 100;
    setText(find("battery"), valid ? fmt(level, "%") : "—");
    setText(find("charge"), valid
      ? razer.charging
        ? "En charge"
        : "Dernier niveau connu"
      : "Niveau indisponible en USB");
    const segments = find("segments"), charge = String(valid ? level : "");
    if (segments.dataset.charge !== charge) {
      segments.dataset.charge = charge;
      segments.innerHTML = Array.from(
        { length: 16 },
        (_, i) =>
          `<i><b style="width:${valid ? Math.max(0, Math.min(100, 16 * level - i * 100)) : 0}%;${valid && level <= 15 ? "background:var(--amber)" : ""}"></b></i>`,
      ).join("");
    }
    const enabled = metrics.filter(([k]) => limit(k, api)).length;
    setText(find("alertStatus"), breaches.size
      ? `${breaches.size} en cours`
      : enabled
        ? `${enabled} seuil${enabled > 1 ? "s" : ""} activé${enabled > 1 ? "s" : ""}`
        : "Aucun seuil");
    const note = find("note");
    note.classList.toggle("warn", breaches.size > 0);
    const intro = !events.length
      ? enabled
        ? "Aucun dépassement enregistré."
        : "Choisis la cloche d’une sonde pour définir son seuil."
      : breaches.size ? "" : "Historique de la session";
    const entries = breaches.size ? [...breaches.values()] : events.slice(0, 4);
    // Avoid re-announcing an unchanged live region at every telemetry tick.
    const lines = [intro, ...entries.map((e) => `${e.at} · ${e.message}`)].filter(Boolean);
    if (note.textContent !== lines.join("")) {
      note.replaceChildren(...lines.map((text) => {
        const line = document.createElement("span");
        line.textContent = text;
        return line;
      }));
    }
    const fanTargets = (sample.gpu_fans || []).filter((f) => finite(f.target_rpm));
    find("gpuTargets").textContent = fanTargets.length
      ? "Consignes GPU · " +
        fanTargets
          .map((f) => "Ventilateur " + (f.index + 1) + " · " + fmt(f.target_rpm, "tr/min"))
          .join("   /   ")
      : "";
    find("gpuTargets").hidden = !fanTargets.length;
    // All mini charts share timestamps. Keep one position for every row, even
    // when an individual sensor is unavailable and its path needs a break.
    const xs = rows.map((s) => (((s.timestamp - start) * 140) / (end - start)).toFixed(2));
    for (const [k, name, unit] of metrics) {
      const { row, choose, now, min, max, alarm, label, path } = cells.get(k),
        stat = stats.get(k),
        rule = limit(k, api);
      row.classList.toggle("on", key === k);
      if (choose.getAttribute("aria-pressed") !== String(key === k))
        choose.setAttribute("aria-pressed", String(key === k));
      setText(now, fmt(sample[k], unit));
      now.classList.toggle("warn", breaches.has(k));
      const reason = finite(sample[k]) ? "" : sample.reasons?.[k] || "Aucune mesure disponible.";
      if (row.title !== reason) row.title = reason;
      setText(min, fmt(stat?.min));
      setText(max, fmt(stat?.max));
      alarm.classList.toggle("active", !!rule);
      setText(label, rule
        ? `${rule.direction === "low" ? "≤" : "≥"} ${fmt(rule.value)}`
        : "");
      const title = `Alerte · ${name}${rule ? (rule.direction === "low" ? " ≤ " : " ≥ ") + fmt(rule.value, unit) : " en " + unit}${breaches.has(k) ? " · en cours" : ""}`;
      if (alarm.title !== title) alarm.title = title;
      if (alarm.getAttribute("aria-label") !== title) alarm.setAttribute("aria-label", title);
      const d = trend(rows, k, xs);
      if (path.getAttribute("d") !== d) path.setAttribute("d", d);
    }
  }
  async function exportCsv(api) {
    const data = readings(api);
    const lines = [["Heure UTC", ...metrics.map(([, name, unit]) => `${name} (${unit})`)].join(";")];
    for (const s of data)
      lines.push(
        [
          new Date(s.timestamp).toISOString(),
          ...metrics.map(([k]) => (finite(s[k]) ? String(s[k]).replace(".", ",") : "")),
        ].join(";"),
      );
    try {
      if (await api.call("export", { csv: lines.join("\r\n") + "\r\n" }))
        api.toast(`${data.length} relevés exportés.`);
    } catch (e) {
      api.toast("Export CSV impossible. Vérifie le dossier de destination.");
    }
  }
  window.drawMonitor = (container, api, metric) => {
    if (byKey.has(metric)) {
      key = metric;
      initialChoice = false;
    }
    if (!stats.size) readings(api).forEach(remember);
    selectedTime = null;
    refreshedBattery = null;
    const icon = api.icon;
    container.innerHTML = `<div class="rcm stack"><style>${css}</style>
      <div class="overview">
        <section class="pad stack">
          <div class="spread wrap">
            <select id="rcm-metric" aria-label="Mesure à tracer">${metrics.map(([k, n, u]) => `<option value="${k}">${n} (${u})</option>`).join("")}</select>
            <div class="segments" aria-label="Plage du graphique">${[1, 5, 15, 60].map((m) => `<button data-period="${m}" class="${m === minutes ? "active" : ""}" aria-pressed="${m === minutes}">${m === 60 ? "1 h" : m + " min"}</button>`).join("")}</div>
          </div>
          <div class="spread wrap"><div class="row wrap"><strong class="metric" id="rcm-current"></strong>
            <button type="button" class="primary small" id="rcm-auto" hidden>${icon("LockOpen")} Activer la lecture automatique</button>
            <button type="button" class="primary small" id="rcm-access" hidden><span id="rcm-access-label">Autoriser la lecture</span></button>
          </div><small id="rcm-bounds"></small></div>
          <div class="chart" id="rcm-chart" tabindex="0" role="group" style="margin-bottom:20px"></div>
        </section>
        <div class="side stack">
          <section class="pad stack grow">
            <div class="spread"><h3 class="row">${icon("Battery")} Souris Razer</h3><button class="flat sq" title="Actualiser par USB" aria-label="Actualiser la batterie" id="rcm-refresh">${icon("RotateCcw")}</button></div>
            <div class="row wrap"><strong id="rcm-battery" class="metric"></strong><small id="rcm-charge"></small></div>
            <div id="rcm-segments" class="battery" aria-hidden="true"></div>
          </section>
          <section class="pad stack grow">
            <div class="spread wrap"><h3 class="row">${icon("Bell")} Alertes</h3><small id="rcm-alertStatus"></small></div>
            <div class="muted alarm-note" id="rcm-note" role="status"></div>
          </section>
        </div>
      </div>
      <section class="card">
        <div class="plotbar wrap"><div><h2>Mesures de la session</h2><small id="rcm-when"></small></div>
          <button id="rcm-export" title="Exporter les 1 200 derniers relevés au maximum">${icon("Download")} Exporter en CSV</button></div>
        <div class="cell muted sm"><span style="text-align:left">Capteur</span><span class="trend">Historique</span><span>Actuel</span><span class="range">Min.</span><span class="range">Max.</span><span>Alerte</span></div>
        ${metrics
          .slice()
          .sort(([a], [b]) => Number(finite(api.sample()?.[b])) - Number(finite(api.sample()?.[a])))
          .map(
            ([k, name, unit, symbol]) => `<div class="cell" id="rcm-${k}">
          <button data-choose="${k}" aria-label="Tracer ${name} en ${unit}">${icon(symbol)} ${name}</button>
          <span class="trend"><svg viewBox="0 0 140 28" preserveAspectRatio="none" aria-hidden="true"><path fill="none" stroke="var(--accent)" stroke-width="1.5" stroke-linecap="round" vector-effect="non-scaling-stroke"/></svg></span>
          <strong class="figure" data-now></strong><span class="range muted" data-min></span><span class="range muted" data-max></span>
          <button data-alarm="${k}" class="limit small flat" aria-label="Alerte pour ${name} en ${unit}">${icon("Bell")}<span></span></button>
        </div>`,
          )
          .join("")}
      </section>
      <small id="rcm-gpuTargets" hidden></small>
      <small>Minima et maxima du tableau depuis le lancement. Les courbes et le CSV conservent jusqu’à 1 200 relevés. Un tiret indique une valeur indisponible. La ventilation GPU indique la consigne du pilote.</small>
      <dialog id="rcm-dialog" aria-label="Configurer une alerte"></dialog>
    </div>`;
    panel = container.querySelector(".rcm");
    nodes.clear();
    cells.clear();
    for (const node of panel.querySelectorAll('[id^="rcm-"]')) nodes.set(node.id.slice(4), node);
    for (const [k] of metrics) {
      const row = find(k), alarm = row.querySelector("[data-alarm]");
      cells.set(k, {
        row, alarm, label: alarm.querySelector("span"), choose: row.querySelector("[data-choose]"),
        now: row.querySelector("[data-now]"), min: row.querySelector("[data-min]"),
        max: row.querySelector("[data-max]"), path: row.querySelector(".trend path"),
      });
    }
    const choose = (k) => {
      key = k;
      initialChoice = false;
      selectedTime = null;
      update(api);
    };
    find("metric").onchange = (e) => choose(e.target.value);
    find("auto").onclick = () => requestAccess(api, true);
    find("access").onclick = () => requestAccess(api);
    find("export").onclick = () => exportCsv(api);
    find("refresh").onclick = async (e) => {
      let button = e.currentTarget;
      button.disabled = true;
      try {
        const source = api.razer();
        const reading = await api.call("razer.check");
        if (!button.isConnected || source !== api.razer()) return;
        refreshedBattery = { source, reading };
        update(api);
      } catch {
        api.toast("Lecture USB de la batterie Razer indisponible.");
      } finally {
        button.disabled = false;
      }
    };
    panel.querySelectorAll("[data-choose]").forEach(
      (b) =>
        (b.onclick = () => {
          choose(b.dataset.choose);
          find("metric").focus();
          panel.scrollIntoView({ block: "start" });
        }),
    );
    panel
      .querySelectorAll("[data-alarm]")
      .forEach((b) => (b.onclick = () => settingsDialog(b.dataset.alarm, api)));
    panel.querySelectorAll("[data-period]").forEach(
      (b) =>
        (b.onclick = () => {
          minutes = Number(b.dataset.period);
          selectedTime = null;
          panel.querySelectorAll("[data-period]").forEach((o) => {
            o.classList.toggle("active", o === b);
            o.setAttribute("aria-pressed", String(o === b));
          });
          update(api);
        }),
    );
    const chart = find("chart");
    graph = prepareChart(chart);
    chart.onpointermove = (e) => {
      const rect = chart.getBoundingClientRect(),
        data = graph.data,
        { start, end } = data;
      selectedTime = start + Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width)) * (end - start);
      cursor(data);
    };
    chart.onpointerleave = chart.onblur = () => {
      selectedTime = null;
      cursor();
    };
    chart.onkeydown = (e) => {
      if (!["ArrowLeft", "ArrowRight", "Home", "End", "Escape"].includes(e.key)) return;
      e.preventDefault();
      const data = graph.data, { rows } = data;
      if (!rows.length) return;
      const i =
        selectedTime === null ? rows.length - 1 : rows.findLastIndex((s) => s.timestamp <= selectedTime);
      selectedTime =
        e.key === "Escape"
          ? null
          : rows[
              e.key === "Home"
                ? 0
                : e.key === "End"
                  ? rows.length - 1
                  : Math.max(0, Math.min(rows.length - 1, i + (e.key === "ArrowRight" ? 1 : -1)))
            ].timestamp;
      cursor(data);
    };
    update(api);
  };
  window.refreshMonitor = update;
  window.monitorTick = (sample, api, visible = true) => {
    if (!sample) return;
    remember(sample);
    alertTick(sample, api);
    if (visible && !document.hidden) update(api);
  };
})();
