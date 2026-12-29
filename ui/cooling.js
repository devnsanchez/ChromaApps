(function () {
  "use strict";
  const labels = {
    kraken_fan: ["Radiateur", "Kraken X2 · PWM", "fan_rpm"],
    kraken_pump: ["Pompe", "Kraken X2 · PWM", "pump_rpm"],
    cha1: ["Prise boîtier 1", "CHA_FAN1", "cha1_rpm"],
    cha2: ["Prise boîtier 2", "CHA_FAN2", "cha2_rpm"],
    cha3: ["Prise boîtier 3", "CHA_FAN3", "cha3_rpm"],
    cpu: ["Prises CPU", "CPU_FAN + OPT", "cpu_rpm"],
    aio: ["Prise AIO", "AIO_PUMP", "aio_rpm"],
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
  // Sensing and fan control can legitimately use different providers.
  // The direct probe reads the curve layout without exercising an actuator.
  window.boardCoolingStatus = (sample, info, channel) => {
    const cpu = display(sample.cpu_temp, "°C");
    const sensor = sample.cpu_sensor === "TSI0" ? "TSI0"
      : sample.cpu_sensor === "CPUTIN" ? "CPUTIN (socket)" : "";
    const reading = !Number.isFinite(sample.cpu_temp) ? "En attente de la température CPU."
      : sample.board_provider === "acpi" && sensor ? `CPU · ${cpu} · ${sensor} via ACPI, sans service ASUS.`
      : sample.board_provider === "asus" ? `CPU · ${cpu} · services ASUS en secours.`
      : `CPU · ${cpu} · origine à vérifier.`;
    const enabled = info?.available === true && (!channel || info.channels?.includes(channel));
    const method = info?.provider === "acpi" ? (enabled ? "Commande directe · Nuvoton via ACPI" : "Commande ACPI indisponible")
      : info?.provider === "asus" ? (enabled ? "Commande via AsusFanControlService" : "Accès à AsusFanControlService à vérifier")
      : "Commande de la carte mère à vérifier";
    const direct = info?.direct;
    const ids = ["cpu", "cha1", "cha2", "cha3", "aio"].filter(id => !channel || id === channel);
    const compatible = ids.filter(id => Array.isArray(direct?.channels) && direct.channels.includes(id));
    const zero = ids.some(id => sample[labels[id][2]] === 0 || (id === "cpu" && sample.cpu_opt_rpm === 0));
    const probe = direct?.readable !== true ? direct?.message || "Lecture des courbes ACPI non confirmée."
      : !compatible.length ? direct.reasons?.[channel] || "Aucune courbe compatible confirmée en accès direct."
      : `Courbes Smart Fan IV lisibles · ${compatible.map(id => labels[id][1]).join(", ")}. L’envoi direct, le suivi des vitesses et le rétablissement des courbes restent à vérifier.`;
    return {reading, method, probe,
      zero: zero ? "Un relevé de 0 tr/min ne suffit pas à identifier une prise libre." : ""};
  };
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

  // An edit only changes a local draft. One confirmed, immutable snapshot
  // at a time may be submitted, including across page changes.
  const notices = new Map();
  let manual = false, redraw = () => {}, lastKraken = "";
  let saveTimer, saving = false, nextSave, saveError = "";
  window.coolingBusy = () => manual || saving || !!nextSave;
  async function saveNext() {
    if (saving || !nextSave) return;
    saving = true;
    const api = nextSave;
    nextSave = null;
    try {
      await api.save();
      saveError = "";
    } catch (e) {
      saveError = `Échec de sauvegarde. ${e.message || e}`;
      api.toast(saveError);
    } finally {
      saving = false;
      if (nextSave && !saveTimer) saveNext();
      redraw();
    }
  }
  const keyOf = (id) => id.startsWith("kraken_") ? "kraken" : id;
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
    let entries = structuredClone(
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
      result = null,
      real = null;
    let sim = false,
      fault = "",
      sample = api.sample() || {};
    let session = sample.cooling_control || {}, checks = session.check,
      checking = false, connectError = "";
    let beforeImport = new Map();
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
    const minimum = (c = channel) => sim ? c.floor : Math.max(c.floor,
      c.control === "asus" ? (checks?.asus?.minimum?.[c.id] ?? 60)
        : c.control === "gpu" ? (checks?.gpu?.min ?? 40) : 0);
    const constrain = (profile, c = channel) => {
      if (sim) return;
      const floor = minimum(c);
      if (profile.fixed != null) profile.fixed = Math.max(profile.fixed, floor);
      for (const point of [...profile.points, ...(profile.gpu_points || [])])
        point[1] = Math.max(point[1], floor);
    };
    const persist = (continuous = false) => {
      if (sim) return;
      remember();
      api.getSettings().cooling = {version: 1, selected: channel.id, channels: structuredClone(entries)};
      nextSave = api;
      clearTimeout(saveTimer);
      saveTimer = null;
      if (continuous) saveTimer = setTimeout(() => {
        saveTimer = null;
        saveNext();
      }, 160);
      else saveNext();
      redraw();
    };
    const edited = (continuous = false) => {
      if (sim) return;
      constrain(p);
      remember();
      persist(continuous);
    };
    const touch = (continuous = false) => {
      ++layoutSeq;
      preset = "custom";
      edited(continuous);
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
    const beginSimulation = () => {
      remember();
      real = {entries, p, preset, channel, branch, beforeImport};
      entries = structuredClone(entries);
      beforeImport = new Map();
      p = structuredClone(p);
      sim = true;
      mem = result = null;
    };
    let firstView = true;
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
      constrain(next);
      p = next;
      preset = Object.hasOwn(presets, variant) ? variant : "balanced";
      branch = "points";
      mem = result = null;
      seq++;
      if (firstView && !session.active?.length) beginSimulation();
      firstView = false;
      render();
    };
    const updateMethod = (boardStatus) => {
      if (!$("#cc-method")) return;
      const onboard =
        channel.id.startsWith("kraken") &&
        p.source === "liquid" &&
        !(p.hysteresis + p.rise + p.fall + p.smoothing);
      $("#cc-method").textContent = sim ? "Simulation · commandes matérielles désactivées"
        : onboard ? "USB direct · Kraken X2 · firmware 6.2 requis"
        : channel.id.startsWith("kraken") ? "Aperçu uniquement · utilise le liquide sans filtres pour programmer le Kraken"
        : channel.id === "gpu" ? "Ventilateurs NVIDIA · régulation par Chroma"
        : (boardStatus || window.boardCoolingStatus(sample, checks?.asus, channel.id)).method;
    };
    const active = () => session.active?.find((row) => row.channel === channel.id);
    function accept(response) {
      session = response;
      if (session.check) checks = session.check;
      if (response.connected && response.sample) {
        sample = { ...sample, cpu_temp: null, board_provider: null, cpu_sensor: null, ...response.sample };
      }
    }
    redraw = () => {
      if (alive() && p) paintControls();
    };
    const refresh = async () => {
      if (checking || !alive()) return;
      checking = true;
      try {
        const scan = await api.call("cooling.check");
        if (scan.session && !manual) accept(scan.session);
        checks = scan;
        connectError = "";
      } catch (e) {
        connectError = e.message || String(e);
      } finally {
        checking = false;
        if (alive()) paintControls();
      }
    };
    function paintControls() {
      if (!$("#cc-access")) return;
      $(".cc-columns").inert = manual;
      $("#cc-sim").disabled = manual;
      const saved = $("#cc-persistence");
      saved.textContent = saveError || (saving || nextSave ? "Sauvegarde…" : "Sauvegarde automatique");
      saved.classList.toggle("cc-alert", !!saveError);
      const key = keyOf(channel.id);
      const sending = manual;
      const locked = manual;
      const running = session.active || [], owns = active();
      const status = (n) => n ? `Chroma · ${n.duty} %` : "";
      const summary = running.map((n) => `${labels[n.channel]?.[0]} ${n.duty} %`).join(" · ");
      $("#cc-session").textContent = summary || (session.elevated ? "Accès avancé ouvert" : "Brouillon local");
      $("#cc-session").title = summary;
      for (const el of $$("[data-cc-channel]")) {
        const row = running.find((n) => n.channel === el.dataset.ccChannel);
        el.classList.toggle("cc-owned", !!row);
        el.title = status(row);
      }
      const show = (selector, visible) => {
        const el = $(selector);
        el.hidden = !visible;
        el.disabled = locked || !visible;
        return el;
      };
      show("#cc-access", !session.elevated && !running.length && !checking);
      show("#cc-end", !!session.connected);
      const group = channel.control, info = checks?.[group];
      const pair = group === "kraken", asus = group === "asus";
      const boardStatus = asus && window.boardCoolingStatus(sample, info, channel.id);
      updateMethod(boardStatus);
      const camActive = pair && sample.kraken_cam_active === true;
      const available = !camActive && info?.available === true && (!asus || info.channels?.includes(channel.id));
      const valid = !result?.fault || result.fault === "hot";
      const readyPair = sample.firmware === "6.2" &&
        sample.liquid_temp >= 15 && sample.liquid_temp < 40 &&
        sample.pump_rpm >= 1000 && sample.pump_rpm <= 3500 &&
        sample.fan_rpm >= 250 && sample.fan_rpm <= 3500;
      const onboard = (v) => !v || (v.source === "liquid" && !(v.hysteresis + v.rise + v.fall + v.smoothing));
      const both = !pair || (onboard(p) && onboard(entries[channel.id === "kraken_pump" ? "kraken_fan" : "kraken_pump"]?.profile));
      const retry = show("#cc-retry", true);
      retry.disabled = locked || !available || !result || !valid || !both ||
        (asus && !Number.isFinite(sample.cpu_temp)) || (pair && !readyPair);
      retry.textContent = notices.has(key) ? "Réessayer…" : "Appliquer au matériel…";
      show("#cc-auto", !!owns);
      show("#cc-full", pair).disabled = locked || !pair || !available;
      show("#cc-scan", !available || pair).disabled = locked || checking;
      $("#cc-state").textContent = sending ? "Envoi en cours…"
        : owns ? `Consigne Chroma · ${owns.duty} %`
        : camActive ? "Lecture seule · NZXT CAM actif"
        : !available ? "Commande à vérifier"
        : pair ? "Brouillon · pompe et radiateur" : "Brouillon · aucun envoi automatique";
      let detail = asus ? "" : channel.requirements;
      if (camActive) detail = "Les mesures restent accessibles. Les modifications restent sur ce PC. Quitte NZXT CAM puis actualise les accès pour régler la pompe et le radiateur dans Chroma.";
      else if (!info) detail = connectError || "Vérification du matériel…";
      else if (!available) {
        detail = info.reasons?.[channel.id] || info.message || "Canal indisponible.";
        if (asus && !session.elevated) detail += running.length
          ? " Termine la session avant d’autoriser l’accès avancé."
          : " Essaie « Autoriser l’accès avancé ».";
      }
      else if (pair) {
        detail = !both ? "Sélectionne Liquide sur les deux canaux et règle les quatre filtres à zéro."
          : sample.firmware !== "6.2" ? "Attente du Kraken X2 avec le firmware 6.2."
          : !readyPair ? "Courbes indisponibles. Vérifie le liquide (15 à moins de 40 °C), la pompe (1 000 à 3 500 tr/min) et le radiateur (250 à 3 500 tr/min)."
          : channel.requirements;
      } else if (asus && !Number.isFinite(sample.cpu_temp)) detail = sample.reasons?.cpu_temp || "Température CPU nécessaire.";
      else if (!asus) detail = `${info.fans} ${info.fans === 1 ? "ventilateur" : "ventilateurs"} · minimum ${info.min} % · 100 % dès 80 °C sur le GPU.`;
      if (pair && !camActive) {
        const other = channel.id === "kraken_pump" ? "kraken_fan" : "kraken_pump";
        const slot = entries[other];
        const mode = slot?.profile?.fixed != null ? `${slot.profile.fixed} %` : presets[slot?.preset] || "Équilibré";
        detail += ` ${labels[other][0]} · ${mode}. Chaque envoi remplace les deux courbes. Les anciennes courbes ne sont pas récupérables.`;
      } else if (asus && available) {
        const signal = info.reported_duty?.[channel.id];
        if (!owns && Number.isFinite(signal)) detail += ` Signal à la vérification · ${signal} %.`;
        if (minimum() > 60 && channel.id !== "aio") detail += ` Minimum sur cette prise · ${minimum()} %.`;
        if (sample.cpu_temp >= 70) detail += " Protection CPU active à 100 %.";
      }
      if (asus) {
        const protection = channel.id === "aio" ? "Seule une consigne de 100 % est autorisée sur AIO_PUMP."
          : "Chroma demande au moins 60 % et atteint 100 % au plus tard à 70 °C sur le CPU.";
        const route = info?.provider === "acpi"
          ? "Chroma conserve Smart Fan IV et ne descend jamais sous la courbe du BIOS."
          : info?.provider === "asus" && info.available === true
            ? "Le service ASUS garde la commande des prises. Chroma évite les écritures ACPI concurrentes."
            : "";
        $("#cc-board").textContent = [route, protection, boardStatus.probe].filter(Boolean).join(" ");
        detail = [boardStatus.reading, detail.trim(), boardStatus.zero].filter(Boolean).join(" ");
      }
      if (channel.id === "cpu") detail += ` CPU_OPT ${display(sample.cpu_opt_rpm, "tr/min")}.`;
      $("#cc-detail").textContent = detail;
      const warning = [notices.get(key), session.error, ...(session.warnings || []), pair && lastKraken].filter(Boolean).join(" ");
      $("#cc-warning").textContent = warning;
      $("#cc-warning").hidden = !warning;
    }
    const change = async (action, args, success) => {
      if (sim || manual || !alive()) return false;
      manual = true;
      ++layoutSeq;
      paintControls();
      try {
        const motor = ["cooling.apply","cooling.kraken_apply","cooling.kraken_full"].includes(action);
        const response = await api.call(action, { ...args, confirm: true, ...(motor ? {approvedAction:action} : {}) });
        if (action === "cooling.apply") notices.delete(args.profile.channel);
        if (action.startsWith("cooling.kraken_")) {
          lastKraken = response.message;
          notices.delete("kraken");
          api.toast(lastKraken);
        } else {
          if (action === "cooling.restore") {
            session = response;
            notices.delete(args.channel);
          } else accept(response);
          if (!response.connected) {
            for (const key of ["cpu_temp", "board_provider", "cpu_sensor", "cpu_rpm", "cpu_opt_rpm", "cha1_rpm", "cha2_rpm", "cha3_rpm", "aio_rpm"]) {
              sample = { ...sample, [key]: null };
            }
            checks = null;
            refresh();
          }
          api.toast(success);
        }
        if (alive()) await evaluate();
      } catch (e) {
        if (action.startsWith("cooling.kraken_")) {
          lastKraken = "Envoi non confirmé. Vérifie les vitesses. " + e.message;
        } else if (action === "cooling.apply") {
          notices.set(args.profile.channel, "Envoi non confirmé. " + e.message);
        }
        throw e;
      } finally {
        manual = false;
        redraw();
      }
    };
    function bindControls() {
      if (sim) return;
      $("#cc-access").onclick = () => api.dialog("Autoriser le moteur de refroidissement ?",
        "<p>Chroma demandera à Windows les droits du processus de refroidissement. Aucune courbe n’est envoyée par cette autorisation.</p>",
        "Autoriser", () => change("cooling.connect", {}, "Accès demandé. Consulte l’état de chaque canal."));
      $("#cc-end").onclick = () => api.dialog("Terminer la session ?",
        "<p>Chroma rendra les ventilateurs NVIDIA au pilote et rétablira les courbes de la carte mère qu’il a remplacées. Les réglages embarqués du Kraken resteront en place.</p>",
        "Terminer la session", () => change("cooling.disconnect", {}, "Session terminée."));
      $("#cc-scan").onclick = refresh;
      $("#cc-auto").onclick = () => {
        const id = channel.id;
        api.dialog(`Libérer ${name(channel)} ?`,
          `<p>${id === "gpu" ? "Les ventilateurs reviendront en mode automatique NVIDIA." : "Chroma rétablira la courbe de la prise relevée avant la prise de contrôle."}</p>`,
          "Rendre le contrôle", () => change("cooling.restore", {channel:id}, "Régulation précédente rétablie."));
      };
      $("#cc-full").onclick = () => api.dialog("Kraken à pleine vitesse ?",
        "<p>La pompe et le radiateur recevront deux courbes à 100 %. Elles remplacent les réglages actuels, même après la fermeture de Chroma. Le Kraken ne permet pas de relire les courbes précédentes.</p>",
        "Envoyer 100 %", () => change("cooling.kraken_full", {}));
      $("#cc-retry").onclick = guard(async () => {
        if (manual || sim || $("#cc-retry").disabled) return;
        const id = channel.id, pair = keyOf(id) === "kraken", ticket = layoutSeq;
        remember();
        const snapshot = structuredClone(entries);
        const stillValid = () => alive() && !sim && !manual && id === channel.id &&
          ticket === layoutSeq && JSON.stringify(entries) === JSON.stringify(snapshot) &&
          !$("#cc-retry").disabled;
        let action = "cooling.apply", args = {profile:snapshot[id].profile};
        const points = curve => curve.map(([t,d]) => esc(t)+" °C → "+esc(d)+" %").join(" · ");
        const draft = args.profile;
        let body = `<p><b>${esc(name(channel))} · ${esc(labels[id][1])}</b> · ${esc(sources[draft.source])}</p>
          <p>${draft.fixed != null ? esc(draft.fixed)+" %" : points(draft.points)}</p>
          ${draft.fixed == null && draft.source === "max" ? "<p>GPU · "+points(draft.gpu_points)+"</p>" : ""}
          <p>Chroma pilotera ce canal jusqu’à restitution. Vérifie les vitesses réelles après envoi. Utilise Rendre le contrôle pour libérer ce canal.</p>`;
        if (pair) {
          const fan = snapshot.kraken_fan?.profile ?? await model("kraken_fan");
          const pump = snapshot.kraken_pump?.profile ?? await model("kraken_pump");
          const plan = await api.call("cooling.kraken_plan", {fan, pump});
          action = "cooling.kraken_apply";
          args = {fan, pump, live:true};
          body = `<p>Le Kraken remplace les deux courbes ensemble. Chroma ne peut pas restaurer les anciennes. Prépare un profil de reprise dans CAM avant de confirmer.</p>
            <p>Une coupure USB peut interrompre le transfert. Vérifie les deux vitesses. Le secours à 100 % remplace aussi les deux courbes.</p>
            <div class="cc-table"><table><thead><tr><th>Liquide</th><th>Radiateur</th><th>Pompe</th></tr></thead><tbody>${plan.rows.map(([t,f,d]) =>
              `<tr><td>${esc(t)} °C</td><td>${esc(f)} %</td><td>${esc(d)} %</td></tr>`).join("")}</tbody></table></div>`;
        }
        if (!stillValid()) return api.toast("Le canal a changé. Vérifie le réglage avant un nouvel essai.");
        let consumed = false;
        api.dialog(pair ? "Programmer les deux courbes du Kraken ?" : "Appliquer cette consigne ?",
          body, pair ? "Programmer les deux courbes" : "Appliquer au matériel", () => {
            if (consumed || !stillValid()) throw Error("Confirmation expirée. Rouvre le récapitulatif.");
            consumed = true;
            return change(action,args,"Commande transmise. Vérifie la vitesse réelle.");
          });
      });
    }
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
        ? (detail || result.reason) + (result.fault ? " · aperçu" : "")
        : "Calcul de la demande…";
      $$("[data-reading]").forEach((node) => {
        node.textContent = rpm(channels.find((c) => c.id === node.dataset.reading));
      });
      paintControls();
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
        const previousCam = sample.kraken_cam_active;
        sample = m || api.sample() || {};
        if (sample.cooling_control && !manual) {
          const disconnected = session.connected === true && sample.cooling_control.connected === false;
          session = sample.cooling_control;
          if (session.check) checks = session.check;
          else if (disconnected && checks) checks = {...checks, asus: undefined};
        }
        if (previousCam !== sample.kraken_cam_active && channel.control === "kraken") paintControls();
        evaluate();
      }
    };
    const movePoint = (i, t, d) => {
      const points = p[branch];
      const prev = points[i - 1],
        next = points[i + 1];
      points[i] = [
        prev && next ? clamp(t, prev[0] + 1, next[0] - 1) : points[i][0],
        next ? clamp(d, prev?.[1] ?? minimum(), next[1]) : 100,
      ];
      touch(graphDrag !== null);
      graph();
    };
    const renderPoints = () => {
      const target = $("#cc-points");
      if (!target) return;
      const list = p[branch];
      if (p.fixed !== null) {
        target.innerHTML = `<label class="cc-fixed">Consigne fixe <input type="range" min="${minimum()}" max="100" value="${p.fixed}"><output>${p.fixed} %</output></label>`;
        target.querySelector("input").oninput = (e) => {
          p.fixed = +e.target.value;
          target.querySelector("output").value = `${p.fixed} %`;
          touch(true);
          graph();
          evaluate();
        };
        return;
      }
      target.innerHTML = `<div class="cc-fields"><span><small>°C</small><small>%</small></span>${list
        .map(
          ([t, d], i) => `
        <span><input type="number" aria-label="Température du point ${i + 1}" data-t="${i}" value="${t}" ${i > 0 && i < list.length - 1 ? `min="${list[i - 1][0] + 1}" max="${list[i + 1][0] - 1}"` : "disabled"}>
        <input type="number" aria-label="Vitesse du point ${i + 1}" data-d="${i}" value="${d}" min="${list[i - 1]?.[1] ?? minimum()}" max="${list[i + 1]?.[1] ?? 100}" ${i === list.length - 1 ? "disabled" : ""}>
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
        duty.min = pts[i - 1]?.[1] ?? minimum();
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
      edited();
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
        <p>Le délai de CAM${Number.isFinite(history.raw.hysteresis_s) ? " (" + history.raw.hysteresis_s + " s)" : ""} et les filtres logiciels ne sont pas repris.</p>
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
      <p>Pompe et radiateur partagent la même échelle de température. Choisis « Liquide » sur les deux canaux et mets les quatre filtres à zéro. Un canal encore vide utilise le modèle Équilibré.</p>
      <button id="cc-plan">Calculer la paire de courbes</button><div id="cc-rows"></div></details>`;
    const render = () => {
      if (!alive()) return;
      graphDrag = null;
      const dual = p.source === "max",
        floor = minimum();
      const cam = inv.cam?.cooling?.[channel.id === "kraken_fan" ? "fan" : "pump"];
      const pairing = channel.id.startsWith("kraken"),
        read = labels[channel.id][2];
      const history = camCurve();
      const canCopy = channels.filter((c) => c.id !== channel.id && c.floor === channel.floor && (sim || c.control === channel.control));
      root.innerHTML = `
      <div class="cc-top">
       <div class="cc-mode"><button id="cc-real" aria-pressed="${!sim}">Mesures du PC</button><button id="cc-sim" aria-pressed="${sim}">Simulateur</button></div>
       <span id="cc-session" class="cc-tag${sim ? " cc-alert" : ""}">${sim ? "Données simulées · régulation en cours inchangée" : "Brouillon local"}</span>
       ${sim ? "" : '<button id="cc-access" hidden>Autoriser l’accès avancé</button><button id="cc-end" hidden>Terminer la session</button><small id="cc-persistence" role="status"></small>'}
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
        <label class="cc-select">Sonde<select id="cc-sensor" title="Changer de sonde reconstruit les points du modèle sélectionné">${options(pairing && !sim && p.source === "liquid" ? {liquid:"Liquide"} : sources, p.source)}</select></label></div>
        <div id="cc-presets" class="cc-mode">${Object.entries(presets)
          .map(([v, label]) => `<button value="${v}" aria-pressed="${preset === v}">${label}</button>`)
          .join("")}</div>
        <div class="cc-metrics"><span><small id="cc-temp-label">${sources[activeSensor()]}</small><b id="cc-temp">—</b></span>
        <span><small>Demande estimée</small><b id="cc-root-value">—</b></span>
        <span><small>${readingLabel()}</small><b id="cc-live" title="${read ? "" : "Retour tr/min à identifier"}">—</b></span>
        </div>
        <div id="cc-reason" role="status"></div>
        ${sim ? "" : `<div class="cc-control">
          <div><b id="cc-state"></b><small id="cc-detail"></small></div>
          <div class="cc-actions">
            <button type="button" id="cc-scan" hidden>Revérifier</button>
            <button type="button" id="cc-auto" hidden>Rendre le contrôle</button>
            <button type="button" id="cc-full" hidden>Secours à 100 %</button>
            <button type="button" id="cc-retry" hidden>Appliquer au matériel…</button>
          </div>
          <small id="cc-warning" class="cc-alert" role="alert" hidden></small>
        </div>`}
        <div class="cc-graph-head">
          ${dual ? `<div class="cc-mode"><button data-cc-branch="points" aria-pressed="${branch === "points"}">CPU</button><button data-cc-branch="gpu_points" aria-pressed="${branch === "gpu_points"}">GPU</button></div>` : `<span>${floor} à 100 % · ${sources[p.source]}</span>`}
          <label class="cc-check"><input id="cc-fixed" type="checkbox" ${p.fixed !== null ? "checked" : ""}> Vitesse fixe</label></div>
        <svg id="cc-svg" role="img" aria-label="Courbe de vitesse en fonction de la température. Ajuste les points au pointeur ou utilise les champs chiffrés sous le graphique."></svg>
        <div id="cc-points"></div>
        <p class="cc-foot">${dual ? "Les pointillés montrent l’autre sonde. " : ""}Minimum de ${floor} %. La protection prévaut sur la courbe et le mode fixe.</p>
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
              `<label>${l}<input data-filter="${k}" type="number" min="0" max="${max}" value="${p[k]}" ${pairing && !sim && !p[k] ? "disabled" : ""}></label>`,
          )
          .join("")}</div>
        <p>La protection passe en priorité dès 50 °C pour le liquide ou 85 °C pour le CPU ou le GPU. Ces seuils servent au simulateur.</p>
        ${canCopy.length ? `<div class="cc-copy"><label>Copier la courbe vers <select id="cc-copy-target">${options(Object.fromEntries(canCopy.map((c) => [c.id, name(c)])))}</select></label><button id="cc-copy">Copier le brouillon</button></div>` : ""}
      </details>
      ${mappingMarkup()}
      ${camMarkup(history)}
      ${pairing ? planMarkup() : ""}
      <div class="cc-block cc-note"><b>${pairing ? "Régulation embarquée" : "Régulation pendant la session"}</b>
      ${channel.control === "asus" && !sim ? '<p id="cc-board"></p>' : ""}
      ${pairing && !sim ? "<p>Le Kraken fonctionne par USB sans NZXT CAM. La conservation des courbes après une coupure de courant et la récupération des profils CAM ne sont pas garanties.</p>" : ""}
      <p>${channel.control === "asus" ? "" : esc(channel.requirements)} ${sim ? "Les essais sont effacés à la sortie du simulateur." : "Les modifications sont conservées sur ce PC. Vérifie le récapitulatif et confirme pour les transmettre. La régulation déjà active continue entre les envois."}</p>
      ${pairing && cam ? `<p>Profil enregistré dans CAM · ${esc(cam.mode || "À vérifier")} / ${esc(cam.source || "À vérifier")} · courbe exacte à vérifier.</p>` : ""}
      </div></div></div>`;
      $("#cc-real").onclick = () => {
        if (!sim) return;
        ++layoutSeq;
        ({entries, p, preset, channel, branch, beforeImport} = real);
        real = null;
        sim = false;
        fault = "";
        mem = result = null;
        sample = api.sample() || {};
        rerender();
      };
      $("#cc-sim").onclick = () => {
        if (sim || manual) return;
        ++layoutSeq;
        beginSimulation();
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
            if (!manual) await switchChannel(channels.find((c) => c.id === el.dataset.ccChannel));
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
            persist(true);
          }),
      );
      if ($("#cc-copy"))
        $("#cc-copy").onclick = guard(async () => {
          const target = $("#cc-copy-target").value;
          const ticket = ++layoutSeq;
          const { profile } = await validate({ ...p, channel: target });
          if (!alive() || ticket !== layoutSeq) return;
          constrain(profile, channels.find(c => c.id === target));
          entries[target] = { profile, preset, mapping: entries[target]?.mapping || {} };
          remember();
          persist();
        });
      if (history) {
        $("#cc-import").onclick = guard(async () => {
          const ticket = ++layoutSeq,
            candidate = await validate(history.profile);
          if (!alive() || ticket !== layoutSeq) return;
          if (!beforeImport.has(channel.id))
            beforeImport.set(channel.id, { profile: structuredClone(p), preset });
          p = candidate.profile;
          preset = "custom";
          branch = "points";
          mem = result = null;
          edited();
          rerender();
          $("#cc-cam").open = true;

        });
        $("#cc-undo").onclick = () => {
          const last = beforeImport.get(channel.id);
          if (!last) return;
          p = last.profile;
          preset = last.preset;
          beforeImport.delete(channel.id);
          branch = "points";
          mem = result = null;
          ++layoutSeq;
          edited();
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

      updateMethod();
      bindControls();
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
      if (!checks) await refresh();
    } catch (e) {
      if (alive()) root.textContent = `Impossible de charger la courbe. ${e.message || e}`;
    }
  };
})();
