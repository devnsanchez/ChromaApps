(() => {
  "use strict";
  const metrics = [
    ["gpu_temp", "Température GPU", "°C", "Thermometer"],
    ["cpu_temp", "Température CPU", "°C", "Thermometer"],
    ["liquid_temp", "Liquide du Kraken", "°C", "Droplets"],
    ["pump_rpm", "Pompe du Kraken", "tr/min", "Gauge"],
    ["fan_rpm", "Ventilateurs du Kraken", "tr/min", "Fan"],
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
  const finite = Number.isFinite;
  const number = new Intl.NumberFormat("fr-FR", { maximumFractionDigits: 1 });
  const time = new Intl.DateTimeFormat("fr-FR", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const fmt = (v, unit = "") => (finite(v) ? `${number.format(v)}${unit ? " " + unit : ""}` : "—");
  const stats = new Map(),
    pending = new Map(),
    breaches = new Map(),
    events = [];
  let key = "gpu_temp",
    minutes = 5,
    panel,
    selectedTime = null,
    lastStamp = 0,
    refreshedBattery;
  const find = (id) => panel.querySelector("#rcm-" + id);
  const css = `
    .rcm{container-type:inline-size}
    .rcm .overview{display:grid;grid-template-columns:minmax(0,1fr) clamp(215px,24%,330px);gap:14px}
    .rcm .chart{position:relative;min-height:140px;height:clamp(140px,19vh,230px);margin:0 6px 0 46px;cursor:crosshair;outline-offset:7px}
    .rcm .chart svg{width:100%;height:100%;overflow:visible}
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
    @container(max-width:605px){.rcm .cell{grid-template-columns:minmax(110px,2fr) minmax(84px,1fr) 92px}.rcm .range{display:none}.rcm .side{grid-template-columns:1fr}.rcm .chart .stamp.middle{display:none}.rcm .cell .icon:first-child{display:none}}
  `;
  // Track session extrema separately from the sliding window used for plotting.
  function remember(s) {
    if (!finite(s?.timestamp) || s.timestamp === lastStamp) return;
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
    for (const [k, name, unit] of metrics) {
      const config = limit(k, api);
      if (!config) {
        pending.delete(k);
        breaches.delete(k);
        continue;
      }
      const v = s[k],
        missing = !finite(v) || !finite(s.timestamp) || Date.now() - s.timestamp > 10000;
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
      (s) => finite(s?.timestamp) && s.timestamp > 0 && s.timestamp < 8.64e15,
    );
  }
  function chartData(api) {
    const all = readings(api);
    const end = all.at(-1)?.timestamp ?? Date.now();
    const rows = all.filter((s) => s.timestamp >= end - minutes * 60000);
    return { rows, start: Math.min(rows[0]?.timestamp ?? end, end - 15000), end };
  }
  function series(rows, k, x, y) {
    let d = "",
      prior = null;
    for (const s of rows) {
      const v = s[k];
      if (!finite(v)) {
        prior = null;
        continue;
      }
      const connected = prior !== null && s.timestamp - prior <= 10000;
      d += `${connected ? "L" : "M"}${x(s.timestamp).toFixed(2)} ${y(v).toFixed(2)}${connected ? "" : "l0 0"}`;
      prior = s.timestamp;
    }
    return d;
  }
  function cursor(api) {
    const chart = find("chart");
    chart.querySelectorAll(".probe,.cursor").forEach((el) => el.remove());
    if (!finite(selectedTime)) return;
    const { rows, start, end } = chartData(api);
    if (!rows.length) return;
    const row = rows.reduce((best, s) =>
      Math.abs(s.timestamp - selectedTime) < Math.abs(best.timestamp - selectedTime) ? s : best,
    );
    const pct = ((row.timestamp - start) / (end - start)) * 100;
    chart.insertAdjacentHTML(
      "beforeend",
      `<span class="cursor" style="left:${pct}%"></span><span class="probe" style="left:${Math.min(78, Math.max(22, pct))}%">${time.format(row.timestamp)} · ${fmt(row[key], byKey.get(key)[2])}</span>`,
    );
  }
  function drawChart(api) {
    const { rows, start, end } = chartData(api),
      chart = find("chart"),
      [, name, unit] = byKey.get(key);
    const values = rows.map((s) => s[key]).filter(finite),
      flag = limit(key, api);
    const low = Math.min(...values),
      high = Math.max(...values);
    find("current").textContent = fmt(api.sample()?.[key], unit);
    find("bounds").textContent = values.length
      ? `Min. ${fmt(low, unit)}   ·   Max. ${fmt(high, unit)}`
      : "";
    const norm = values.length ? [low, high] : [0, 1];
    if (flag && values.length) norm.push(flag.value);
    const min = Math.min(...norm),
      max = Math.max(...norm);
    const interval = Math.max(1, Math.ceil((max - min) / 4));
    const base = Math.max(0, Math.floor(min - interval / 2));
    const top = Math.max(base + 4 * interval, Math.ceil(max + interval * 0.5));
    const x = (t) => ((t - start) / (end - start)) * 1000,
      y = (v) => (160 * (top - v)) / (top - base);
    const d = series(rows, key, x, y),
      last = rows.at(-1);
    const horizontal = [0, 40, 80, 120, 160],
      ticks = [0, 0.25, 0.5, 0.75, 1];
    chart.innerHTML = `<svg viewBox="0 0 1000 160" preserveAspectRatio="none" aria-hidden="true">
      <path d="${horizontal.map((n) => `M0 ${n}h1000`).join("")} ${ticks.map((n) => `M${1000 * n} 0v160`).join("")}" fill="none" stroke="var(--line)" vector-effect="non-scaling-stroke"/>
      ${flag && values.length ? `<path d="M0 ${y(flag.value)}H1000" stroke="var(--amber)" stroke-dasharray="5 6" vector-effect="non-scaling-stroke"/>` : ""}
      <path d="${d}" fill="none" stroke="var(--accent)" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>
      </svg>
      ${values.length ? horizontal.map((n) => `<span class="tick" style="top:${n / 1.6}%">${fmt(top - ((top - base) * n) / 160)}</span>`).join("") : ""}
      ${rows.length > 1 ? ticks.map((n, i) => `<span class="stamp ${i % 2 ? "middle" : ""}" style="left:${n * 100}%;${n === 1 ? "transform:translateX(-100%)" : n === 0 ? "transform:none" : ""}">${time.format(start + (end - start) * n)}</span>`).join("") : ""}
      ${finite(last?.[key]) ? `<span style="position:absolute;right:-4px;top:calc(${y(last[key]) / 1.6}% - 4px);border-radius:50%;width:8px;height:8px;background:var(--accent);box-shadow:0 0 0 5px var(--soft)"></span>` : ""}
      ${!values.length ? '<div class="empty"><p></p></div>' : ""}`;
    if (!values.length)
      chart.querySelector("p").textContent =
        api.sample()?.reasons?.[key] || "En attente du premier relevé.";
    chart.setAttribute(
      "aria-label",
      `${name}, ${fmt(last?.[key], unit)}. ${find("bounds").textContent}. Utiliser les flèches pour parcourir les mesures.`,
    );
    cursor(api);
  }
  function update(api) {
    if (!panel?.isConnected) return;
    const sample = api.sample() || {},
      { rows, start, end } = chartData(api);
    const age = finite(sample.timestamp)
      ? Math.max(0, Math.round((Date.now() - sample.timestamp) / 1000))
      : null;
    find("when").textContent =
      age === null
        ? "En attente"
        : `Relevé à ${time.format(sample.timestamp)}${age >= 10 ? ` · ancien de ${age} s` : ""}`;
    find("when").classList.toggle("warn", age >= 10);
    find("export").disabled = !rows.length;
    find("metric").value = key;
    drawChart(api);
    const razer = refreshedBattery || api.razer() || {},
      level = razer.battery;
    const valid = finite(level) && level >= 0 && level <= 100;
    find("battery").textContent = valid ? fmt(level, "%") : "—";
    find("charge").textContent = valid
      ? razer.charging
        ? "En charge"
        : "Dernier niveau connu"
      : "Niveau indisponible en USB";
    find("segments").innerHTML = Array.from(
      { length: 16 },
      (_, i) =>
        `<i><b style="width:${valid ? Math.max(0, Math.min(100, 16 * level - i * 100)) : 0}%;${valid && level <= 15 ? "background:var(--amber)" : ""}"></b></i>`,
    ).join("");
    const enabled = metrics.filter(([k]) => limit(k, api)).length;
    find("alertStatus").textContent = breaches.size
      ? `${breaches.size} en cours`
      : enabled
        ? `${enabled} seuil${enabled > 1 ? "s" : ""} activé${enabled > 1 ? "s" : ""}`
        : "Aucun seuil";
    const note = find("note");
    note.replaceChildren();
    note.classList.toggle("warn", breaches.size > 0);
    if (!events.length)
      note.textContent = enabled
        ? "Aucun dépassement enregistré."
        : "Choisis la cloche d’une sonde pour définir son seuil.";
    else if (!breaches.size) note.textContent = "Historique de la session";
    for (const e of breaches.size ? [...breaches.values()] : events.slice(0, 4)) {
      const p = document.createElement("span");
      p.textContent = `${e.at} · ${e.message}`;
      note.append(p);
    }
    const fanTargets = (sample.gpu_fans || []).filter((f) => finite(f.target_rpm));
    find("gpuTargets").textContent = fanTargets.length
      ? "Consignes GPU · " +
        fanTargets
          .map((f) => "Ventilateur " + (f.index + 1) + " · " + fmt(f.target_rpm, "tr/min"))
          .join("   /   ")
      : "";
    find("gpuTargets").hidden = !fanTargets.length;
    for (const [k, name, unit] of metrics) {
      const row = find(k),
        stat = stats.get(k),
        rule = limit(k, api);
      row.classList.toggle("on", key === k);
      row.querySelector("[data-choose]").setAttribute("aria-pressed", String(key === k));
      row.querySelector("[data-now]").textContent = fmt(sample[k], unit);
      row.querySelector("[data-now]").classList.toggle("warn", breaches.has(k));
      row.title = finite(sample[k]) ? "" : sample.reasons?.[k] || "Aucune mesure disponible.";
      row.querySelector("[data-min]").textContent = fmt(stat?.min);
      row.querySelector("[data-max]").textContent = fmt(stat?.max);
      const button = row.querySelector("[data-alarm]");
      button.classList.toggle("active", !!rule);
      button.querySelector("span").textContent = rule
        ? `${rule.direction === "low" ? "≤" : "≥"} ${fmt(rule.value)}`
        : "";
      button.title = `Alerte · ${name}${rule ? " " + fmt(rule.value, unit) : ""}`;
      const vals = rows.map((s) => s[k]).filter(finite);
      const max = Math.max(...vals),
        min = Math.min(...vals);
      const d = vals.length
        ? series(
            rows,
            k,
            (t) => ((t - start) * 140) / (end - start),
            (v) => (max === min ? 14 : 25 - (22 * (v - min)) / (max - min)),
          )
        : "";
      row.querySelector(".trend path").setAttribute("d", d);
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
    if (byKey.has(metric)) key = metric;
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
          <div class="spread wrap"><strong class="metric" id="rcm-current"></strong><small id="rcm-bounds"></small></div>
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
    const choose = (k) => {
      key = k;
      selectedTime = null;
      update(api);
    };
    find("metric").onchange = (e) => choose(e.target.value);
    find("export").onclick = () => exportCsv(api);
    find("refresh").onclick = async (e) => {
      let button = e.currentTarget;
      button.disabled = true;
      try {
        refreshedBattery = await api.call("razer.check");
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
    chart.onpointermove = (e) => {
      const rect = chart.getBoundingClientRect(),
        { start, end } = chartData(api);
      selectedTime = start + Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width)) * (end - start);
      cursor(api);
    };
    chart.onpointerleave = chart.onblur = () => {
      selectedTime = null;
      cursor(api);
    };
    chart.onkeydown = (e) => {
      if (!["ArrowLeft", "ArrowRight", "Home", "End", "Escape"].includes(e.key)) return;
      e.preventDefault();
      const { rows } = chartData(api);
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
      cursor(api);
    };
    update(api);
  };
  window.monitorTick = (sample, api) => {
    if (!sample) return;
    remember(sample);
    alertTick(sample, api);
    if (!document.hidden && panel?.isConnected) update(api);
  };
})();
