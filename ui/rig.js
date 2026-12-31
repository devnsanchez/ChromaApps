// Original vector schematic, with separate physical RGB targets.
function drawRig(zones, layout, tower, front = false, arranging = false) {
  const has = (k) => zones.includes(k);
  const hasCase = has("board") || has("ring") || has("logo");
  const screen = front || has("monitor");
  // Keep the same coordinate system throughout a move and after saving it.
  const custom = arranging || Object.keys(layout).length > 0;
  if (tower && !hasCase)
    return '<svg role="img" aria-label="Tour non détectée"><text x="50%" y="50%" text-anchor="middle" fill="var(--muted)">Aucune zone de la tour détectée</text></svg>';
  const a = (n, fn) => Array.from({ length: n }, (_, i) => fn(i)).join("");
  const attr = (k) => `data-device="${k}" style="color:var(--z-${k})"`;
  const place = (name, x, y, inside) =>
    `<g data-place="${name}" transform="translate(${Number(layout[name]?.[0] ?? x)} ${Number(layout[name]?.[1] ?? y)})">${inside}</g>`;
  const fan = (
    x,
    y,
    r,
    k,
  ) => `<g transform="translate(${x} ${y}) scale(${r / 50})" ${attr(k)}><rect x="-53" y="-53" width="106" height="106" rx="9" fill="#11141c" stroke="#424451"/>
    <circle r="49" fill="#0c0e18" stroke="#343644" stroke-width="2"/>
    ${a(9, (i) => `<path transform="rotate(${i * 40})" d="M0 -9 Q-32 -19 -20 -37 Q-8 -44 4 -42 Q-12 -21 6 -10" fill="url(#blade)" stroke="#464954" stroke-width=".5"/>`)}
    <circle r="40" fill="currentColor" opacity=".18"/>
    <circle r="14" fill="url(#metal)" stroke="#525469"/><circle r="10" fill="#0b0c12"/>
    <circle r="45" fill="none" stroke="currentColor" stroke-width="11" opacity=".85" filter="url(#bloom)"/>
    <circle r="45" fill="none" stroke="currentColor" stroke-width="5"/><circle r="45" fill="none" stroke="#fff" stroke-width="1.25" opacity=".6"/></g>`;
  const defs = `<defs>
    <pattern id="grid" width="32" height="32" patternUnits="userSpaceOnUse"><path d="M0 3H6M3 0V6" stroke="var(--border)" opacity=".16"/></pattern>
    <pattern id="mesh" width="5" height="5" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r="1.75" fill="#080910"/></pattern>
    <linearGradient id="frame" x1="0" x2=".9" y1="0" y2=".6"><stop stop-color="#484b59"/><stop offset=".46" stop-color="#1b1d27"/><stop offset="1" stop-color="#0e0e15"/></linearGradient>
    <linearGradient id="metal" x1="0" x2=".3" y1="0" y2="1"><stop stop-color="#5a5d6e"/><stop offset=".7" stop-color="#242531"/><stop offset="1" stop-color="#171821"/></linearGradient>
    <linearGradient id="blade"><stop stop-color="#0f1018"/><stop offset="1" stop-color="#555668"/></linearGradient>
    <linearGradient id="key" x2="0" y2="1"><stop stop-color="#373946"/><stop offset="1" stop-color="#191a25"/></linearGradient>
    <linearGradient id="caseGlass" x2="1" y2=".6">
      <stop stop-color="#becfff" stop-opacity=".18"/><stop offset=".37" stop-color="#abcfff" stop-opacity=".04"/>
      <stop offset=".372" stop-color="#243546" stop-opacity=".02"/><stop offset="1" stop-color="#61719a" stop-opacity=".14"/>
    </linearGradient>
    <linearGradient id="edge" x2=".12" y2="1"><stop stop-color="#a1adc4"/><stop offset=".45" stop-color="#35384a"/><stop offset="1" stop-color="#697080"/></linearGradient>
    <linearGradient id="floor" x2="0" y2="1"><stop stop-color="var(--border)" stop-opacity="0"/><stop offset=".56" stop-color="var(--border)" stop-opacity=".12"/><stop offset="1" stop-color="var(--border)" stop-opacity="0"/></linearGradient>
    <radialGradient id="spill" r=".49"><stop stop-color="#fff"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>
    <mask id="pool" maskContentUnits="objectBoundingBox"><rect width="1" height="1" fill="url(#spill)"/></mask>
    <filter id="bloom" x="-80%" y="-80%" width="260%" height="260%"><feGaussianBlur stdDeviation="5"/></filter>
    <filter id="halo" x="-50%" y="-60%" width="200%" height="220%"><feGaussianBlur stdDeviation="20"/></filter>
    </defs>`;
  const monitor = front ? place("monitor",65,72,monitorFront()) : has("monitor")
    ? place(
        "monitor",
        65,
        72,
        `<g ${attr("monitor")}>
    <rect x="4" y="6" width="344" height="186" rx="19" fill="currentColor" filter="url(#halo)" opacity=".55"/>
    <path d="M128 249 L171 223 L247 251 L233 255 L174 241 L116 254 Z" fill="#11111a" stroke="#5b5c6e"/>
    <rect x="162" y="172" width="27" height="69" rx="5" fill="url(#metal)" stroke="#4b4d60"/>
    <path d="M10 6 H342 Q351 6 351 15 V194 Q351 202 342 202 H10 Q1 202 1 194 V15 Q1 6 10 6" fill="#090a0f" stroke="#68697b" stroke-width="2"/>
    <rect x="7" y="12" width="338" height="182" rx="4" fill="url(#frame)"/>
    <path d="M9 15 L119 87 L109 170 L8 190 M344 15 L236 87 L246 170 L344 190" fill="#181923" stroke="#363847"/>
    <path d="M10 28L93 96V157L10 181M342 28L258 96V157L342 181" fill="none" stroke="currentColor" stroke-width="8" filter="url(#bloom)"/>
    <path d="M10 28L93 96V157L10 181M342 28L258 96V157L342 181" fill="none" stroke="currentColor" stroke-width="2.7"/>
    <path d="M85 72L113 47H239L267 72V160L240 179H112L85 160Z" fill="url(#frame)" stroke="#515465"/>
    <path d="M98 81L121 60H231L254 81V149L231 166H121L98 149Z" fill="url(#mesh)"/>
    <rect x="119" y="71" width="113" height="79" rx="18" fill="#0e1019"/>
    <g transform="translate(176 110)" fill="none" stroke="currentColor" stroke-width="5" stroke-linecap="round"><path d="M17 -17 A24 24 0 1 0 17 17 M9 -9 A13 13 0 1 0 9 9 M20 0h1"/><circle r="21" filter="url(#bloom)" opacity=".6"/></g>
    <rect x="150" y="164" width="52" height="21" rx="6" fill="url(#metal)"/>
    <path d="M145 195 H207" stroke="currentColor" stroke-width="2.6"/>
    </g>`,
      )
    : "";
  const keys = has("keyboard")
    ? place(
        "keyboard",
        60,
        350,
        `<g ${attr("keyboard")} transform="matrix(1.05 0 -.19 .84 10 0)">
    <rect x="-75" y="-38" width="440" height="190" fill="currentColor" opacity=".36" mask="url(#pool)" pointer-events="none"/>
    <rect x="-2" y="7" width="294" height="100" rx="7" fill="currentColor" opacity=".65" filter="url(#bloom)" pointer-events="none"/>
    <rect width="290" height="103" rx="6" fill="#070910" stroke="#464d62" stroke-width="2"/>
    <rect width="290" height="98" rx="6" fill="#070910" stroke="#67697c" stroke-width="1.8"/>
    <rect x="5" y="4" width="280" height="89" rx="3" fill="currentColor" opacity=".86"/>
    ${a(6, (j) =>
      a(19, (i) => {
        if (j === 5 && i > 3 && i < 10) return "";
        let x = 6 + i * 14.7,
          y = 5 + j * 15;
        let w = j === 5 && i === 3 ? 101 : 13;
        return `<rect x="${x}" y="${y}" width="${w}" height="14" rx="1.8" fill="#0d0f18"/><rect x="${x+1}" y="${y}" width="${w-2}" height="11" rx="1.6" fill="url(#key)"/><rect x="${x + w / 2 - 2}" y="${y + 4}" width="4" height="2" rx=".7" fill="currentColor"/>`;
      }),
    )}
    <path d="M10 96H280" stroke="currentColor" stroke-width="2"/></g>`,
      )
    : "";
  const mouse = has("mouse")
    ? place(
        "mouse",
        413,
        389,
        `<g ${attr("mouse")} transform="rotate(15)">
    <ellipse rx="25" ry="40" fill="currentColor" opacity=".62" filter="url(#bloom)"/><path d="M0 -40 C23 -40 20 -14 24 4 Q30 40 0 40 Q-29 40 -23 2 C-20 -17 -24 -41 0 -40Z" fill="url(#metal)" stroke="#67697a"/>
    <path d="M0 -40V-5M-21 -10L0 -4L22 -10" stroke="#111221" stroke-width="2" fill="none"/><rect x="-3" y="-32" width="6" height="17" rx="3" fill="currentColor"/><path d="M-6 14L0 22L6 14L0 9Z" fill="currentColor"/></g>`,
      )
    : "";
  const dock = has("dock")
    ? place(
        "dock",
        445,
        304,
        `<g ${attr("dock")}><path d="M-26 20L-18 -14H17L26 20Z" fill="url(#metal)" stroke="#646474"/><rect x="-18" y="-19" width="36" height="12" rx="4" fill="#10111d" stroke="#686778"/><path d="M-19 18H20" stroke-width="5" stroke="currentColor"/><path d="M-22 19H22" stroke-width="9" filter="url(#bloom)" stroke="currentColor"/></g>`,
      )
    : "";
  const pc =
    hasCase
      ? place(
          "pc",
          tower ? 0 : 480,
          tower ? 0 : 36,
          `<g transform="scale(${tower || custom ? 1 : 1.12})" ${has("board") ? attr("board") : 'color="#475063"'}>
    <g pointer-events="none">
      <rect x="-96" y="-66" width="500" height="478" fill="currentColor" mask="url(#pool)" opacity=".28"/>
      <rect x="-87" y="237" width="450" height="116" fill="#030510" mask="url(#pool)" opacity=".64"/>
      <rect x="23" y="254" width="341" height="95" fill="currentColor" mask="url(#pool)" opacity=".42"/>
    </g>
    <rect x="8" y="25" width="192" height="272" rx="6" fill="#090a10" stroke="url(#edge)" stroke-width="1.5"/>
    <path d="M8 25L72 2H266L201 25Z" fill="url(#metal)" stroke="url(#edge)"/>
    <path d="M30 21L75 6H237L192 21Z" fill="url(#mesh)"/>
    <path d="M200 25L266 2V269L200 296Z" fill="url(#frame)" stroke="url(#edge)" stroke-width="1.6"/>
    <path d="M204 29L262 9V264L204 288Z" fill="url(#mesh)"/>
    ${has("board")?`<g transform="translate(233 64) skewY(-20) scale(.69 1)">${fan(0,0,36,"board")}${fan(0,81,36,"board")}${fan(0,162,36,"board")}</g>`:""}
    <path d="M201 25L266 2V269L201 296Z" fill="url(#caseGlass)" pointer-events="none"/>
    <rect x="16" y="34" width="176" height="246" rx="3" fill="#090a10" stroke="#363848"/>
    <rect x="24" y="42" width="160" height="23" fill="url(#metal)" stroke="#353846"/>
    <rect x="25" y="43" width="158" height="17" fill="url(#mesh)"/>
    <path d="M28 63H180" stroke="currentColor" stroke-width="2"/>
    <path d="M25 73H141V170H25Z" fill="#1e1f2c" stroke="#454659"/>
    ${a(4, (i) => `<rect x="${109 + i * 8}" y="79" width="5" height="79" rx="2" fill="url(#metal)" stroke="#606273"/><path d="M${111 + i * 8} 83v65" stroke="currentColor" stroke-width="1.7"/>`)}
    <rect x="27" y="78" width="24" height="71" fill="url(#metal)"/><path d="M29 82L47 100M29 90L47 108" stroke="currentColor" stroke-width="3"/>
    <rect x="24" y="177" width="148" height="32" fill="url(#metal)" stroke="#515360"/>
    ${a(32, (i) => `<path d="M${27 + 4.4 * i} 183v8" stroke="#0d0e16" stroke-width="2"/>`)}
    <path d="M33 201H157M28 63H180" stroke="currentColor" stroke-width="6" filter="url(#bloom)"/>
    <path d="M33 201H157" stroke="currentColor" stroke-width="2.8"/><path d="M24 224H182V272H24Z" fill="url(#frame)"/>
    <rect x="34" y="233" width="136" height="28" fill="url(#mesh)"/>
    <rect x="21" y="296" width="28" height="7" rx="2" fill="#080910"/><rect x="158" y="296" width="28" height="7" rx="2" fill="#080910"/>
    ${
      has("ring") || has("logo")
        ? `<path d="M80 119 C116 210 157 136 153 65 M88 112 C130 180 171 122 165 65" fill="none" stroke="#505362" stroke-width="8"/><path d="M80 119 C116 210 157 136 153 65 M88 112 C130 180 171 122 165 65" fill="none" stroke="#161722" stroke-width="5.5"/>
    <g ${has("ring") ? attr("ring") : 'color="#475063"'}><circle cx="79" cy="116" r="27" fill="#090812" stroke="currentColor" stroke-width="7" filter="url(#bloom)"/><circle cx="79" cy="116" r="24" fill="#0d0e16" stroke="currentColor" stroke-width="4"/><circle cx="79" cy="116" r="20" stroke="currentColor" fill="none"/></g>
    <g ${has("logo") ? attr("logo") : 'color="#727783"'}><circle cx="79" cy="116" r="17" fill="#0b0d13"/><text x="79" y="119.5" text-anchor="middle" fill="currentColor" font-family="Segoe UI" font-size="10" font-weight="800">NZXT</text></g>`
        : ""
    }
    <rect x="16" y="34" width="176" height="246" rx="3" fill="url(#caseGlass)" pointer-events="none"/>
    <path d="M21 288H187" stroke="currentColor" stroke-width="2"/>
    </g>`,
        )
      : "";
  // Fixed callouts only fit the factory layout. A saved arrangement always wins.
  const guides = tower || custom || screen ? "" : [
    ["ring", 95, 376, 543, 143],
    ["logo", 166, 346, 545, 166],
    ["board", 237, 422, 510, 261],
  ].filter(([k]) => has(k)).map(([k, y, bend, x, end]) =>
    `<g class="guide" ${attr(k)}>
      <rect x="60" y="${y-32}" width="223" height="53" fill="transparent"/>
      <circle cx="77" cy="${y}" r="8" fill="currentColor" stroke="#99a1b3" stroke-opacity=".6"/>
      <title>${esc(label(k))} · Couleur de base</title>
      <text x="103" y="${y-2}" fill="var(--text)" font-size="19" font-weight="600">${esc(String(label(k)).length > 13 ? names[k] : label(k))}</text>
      <text x="103" y="${y+19}" fill="var(--muted)" font-family="var(--mono)" font-size="15" data-rig-hex="${k}"></text>
      <path d="M282 ${y}H${bend}L${bend + Math.abs(end-y)} ${end}H${x}" stroke="var(--border)" opacity=".62" fill="none" pointer-events="none"/>
      <circle cx="${x}" cy="${end}" r="4" fill="currentColor" stroke="#fff" stroke-width="1.2"/>
    </g>`).join("");
  const box = tower ? "-65 -26 400 365" : custom ? "0 0 800 500"
    : hasCase ? "0 0 800 480" : screen ? "-10 0 540 500"
    : keys ? "0 210 530 310" : mouse ? "265 250 290 225" : "335 223 220 166";
  return `<svg viewBox="${box}" role="group" aria-label="Schéma des zones lumineuses">${defs}
    ${tower ? "" : `<rect x="-800" y="-200" width="2400" height="500" fill="url(#grid)"/>
    <g fill="none" stroke="url(#floor)">
      ${a(31, i => `<path d="M${(i-15)*78+400} 282L${(i-15)*138+400} 514"/>`)}
      ${a(8, i => `<path d="M-800 ${292+i*i*4}h2400v1"/>`)}
    </g>${monitor}${keys}${mouse}${dock}`}
    ${pc}${guides}</svg>`;
}
// Schéma du PG32UCDMR vu de face. Les repères ne simulent pas une mesure.
function monitorFront(legend = false) {
  return `<g ${legend ? "" : 'data-act="showFront" style="cursor:pointer"'}>
    <defs>
      <linearGradient id="glassFront" x1="0" x2="1" y1="0" y2="1"><stop stop-color="#161931"/><stop offset=".6" stop-color="#0b0e1a"/><stop offset="1" stop-color="#221336"/></linearGradient>
      <linearGradient id="ribbonFront" x1="0" x2="1"><stop stop-color="#54b2f6"/><stop offset=".45" stop-color="#9d6dff"/><stop offset="1" stop-color="#fb6499"/></linearGradient>
      <radialGradient id="footLight"><stop stop-color="#ff4951" stop-opacity=".85"/><stop offset="1" stop-color="#e12531" stop-opacity="0"/></radialGradient>
    </defs>
    <title>Logo de façade et projection du pied</title>
    <ellipse cx="176" cy="250" rx="125" ry="15" fill="#060810" opacity=".48"/>
    <path d="M165 192H187L189 225L262 249L252 254L176 235L97 254L89 250L163 225Z" fill="#262b37" stroke="#626679" stroke-width="1.5"/>
    <rect x="1" y="2" width="350" height="201" rx="8" fill="#05060a" stroke="#737686" stroke-width="2"/>
    <rect x="6" y="7" width="340" height="188" rx="3" fill="url(#glassFront)"/>
    ${[0,1,2,3,4,5,6,7,8,9,10,11].map(i=>`<path d="M7 ${98+i*6} C95 ${26+i*9},162 ${201-i*8},255 ${107-i*4} S321 ${91-i*5},345 ${82-i*4}" fill="none" stroke="url(#ribbonFront)" stroke-width="1.3" opacity="${0.25+i*.045}"/>`).join("")}
    <path d="M151 201H201L192 213H160Z" fill="#13141b" stroke="#737687"/>
    <path d="M166 205L178 207L187 204L179 210Z" fill="#ff424e"/>
    <ellipse cx="176" cy="252" rx="48" ry="11" fill="url(#footLight)"/>
    <path d="M151 251L173 254L200 249L178 257Z" fill="#ff565e"/>
    ${legend ? `<g stroke="#c9cadb" stroke-width="1.2" fill="none"><path d="M194 207H272L287 192"/><path d="M149 253H73L58 238"/></g>
      <g fill="#e1d7ff"><circle cx="293" cy="185" r="13"/><circle cx="52" cy="231" r="13"/></g>
      <g fill="#211332" font-size="16" font-family="Segoe UI" text-anchor="middle" font-weight="700"><text x="293" y="191">1</text><text x="52" y="237">2</text></g>` : ""}
  </g>`;
}
