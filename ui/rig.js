// Original vector schematic, with separate physical RGB targets.
function drawRig(zones, layout, tower, front = false) {
  const has = (k) => zones.includes(k);
  const a = (n, fn) => Array.from({ length: n }, (_, i) => fn(i)).join("");
  const attr = (k) => `data-device="${k}" style="color:var(--z-${k})"`;
  const place = (name, x, y, inside) =>
    `<g data-place="${name}" transform="translate(${Number(layout[name]?.[0] ?? x)} ${Number(layout[name]?.[1] ?? y)})">${inside}</g>`;
  const fan = (
    x,
    y,
    r,
    k,
  ) => `<g transform="translate(${x} ${y}) scale(${r / 50})" ${attr(k)}><rect x="-53" y="-53" width="106" height="106" rx="9" fill="#141620" stroke="#424451"/>
    <circle r="49" fill="#0c0e18" stroke="#343644" stroke-width="2"/>
    ${a(9, (i) => `<path transform="rotate(${i * 40})" d="M0 -9 Q-32 -19 -20 -37 Q-8 -44 4 -42 Q-12 -21 6 -10" fill="url(#blade)" stroke="#464954" stroke-width=".5"/>`)}
    <circle r="12" fill="#292b35" stroke="#525469"/><circle r="7" fill="#0b0c12"/>
    <circle r="45" fill="none" stroke="currentColor" stroke-width="8" opacity=".8" filter="url(#bloom)"/>
    <circle r="45" fill="none" stroke="currentColor" stroke-width="3"/><circle r="46" fill="none" stroke="#fff" opacity=".32"/></g>`;
  const defs = `<defs>
    <pattern id="grid" width="21" height="21" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r=".75" fill="#b9bbda" opacity=".19"/></pattern>
    <pattern id="mesh" width="5" height="5" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r="1.75" fill="#080910"/></pattern>
    <linearGradient id="frame" x1="0" x2=".9" y1="0" y2=".6"><stop stop-color="#484b59"/><stop offset=".46" stop-color="#1b1d27"/><stop offset="1" stop-color="#0e0e15"/></linearGradient>
    <linearGradient id="metal" x1="0" x2=".3" y1="0" y2="1"><stop stop-color="#5a5d6e"/><stop offset=".7" stop-color="#242531"/><stop offset="1" stop-color="#171821"/></linearGradient>
    <linearGradient id="blade"><stop stop-color="#0f1018"/><stop offset="1" stop-color="#555668"/></linearGradient>
    <linearGradient id="key" x2="0" y2="1"><stop stop-color="#373946"/><stop offset="1" stop-color="#191a25"/></linearGradient>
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
        72,
        366,
        `<g ${attr("keyboard")} transform="matrix(1 0 -.19 .81 10 0)">
    <rect x="-2" y="1" width="294" height="100" rx="7" fill="currentColor" opacity=".65" filter="url(#bloom)"/>
    <rect width="290" height="98" rx="6" fill="#070910" stroke="#67697c" stroke-width="1.8"/>
    <rect x="5" y="4" width="280" height="89" rx="3" fill="currentColor" opacity=".62"/>
    ${a(6, (j) =>
      a(19, (i) => {
        if (j === 5 && i > 3 && i < 10) return "";
        let x = 6 + i * 14.7,
          y = 5 + j * 15;
        let w = j === 5 && i === 3 ? 101 : 13;
        return `<rect x="${x}" y="${y}" width="${w}" height="12" rx="1.6" fill="url(#key)"/><rect x="${x + w / 2 - 2}" y="${y + 4}" width="4" height="3" rx=".7" fill="currentColor"/>`;
      }),
    )}
    <path d="M10 96H280" stroke="currentColor" stroke-width="2"/></g>`,
      )
    : "";
  const mouse = has("mouse")
    ? place(
        "mouse",
        413,
        398,
        `<g ${attr("mouse")} transform="rotate(15)">
    <ellipse rx="25" ry="40" fill="currentColor" opacity=".62" filter="url(#bloom)"/><path d="M0 -40 C23 -40 20 -14 24 4 Q30 40 0 40 Q-29 40 -23 2 C-20 -17 -24 -41 0 -40Z" fill="url(#metal)" stroke="#67697a"/>
    <path d="M0 -40V-5M-21 -10L0 -4L22 -10" stroke="#111221" stroke-width="2" fill="none"/><rect x="-3" y="-32" width="6" height="17" rx="3" fill="currentColor"/><path d="M-6 14L0 22L6 14L0 9Z" fill="currentColor"/></g>`,
      )
    : "";
  const dock = has("dock")
    ? place(
        "dock",
        477,
        322,
        `<g ${attr("dock")}><path d="M-26 20L-18 -14H17L26 20Z" fill="url(#metal)" stroke="#646474"/><rect x="-18" y="-19" width="36" height="12" rx="4" fill="#10111d" stroke="#686778"/><path d="M-19 18H20" stroke-width="5" stroke="currentColor"/><path d="M-22 19H22" stroke-width="9" filter="url(#bloom)" stroke="currentColor"/></g>`,
      )
    : "";
  const pc =
    has("board") || has("logo")
      ? place(
          "pc",
          tower ? 0 : 515,
          tower ? 0 : 77,
          `<g ${has("board") ? attr("board") : ""}>
    <rect x="8" y="25" width="192" height="272" rx="8" fill="#090a10" stroke="#5a5c6e"/>
    <path d="M8 25L55 2H242L201 25Z" fill="url(#metal)" stroke="#595a69"/>
    <path d="M30 21L59 7H211L190 21Z" fill="url(#mesh)"/>
    <path d="M200 25L242 2V269L200 296Z" fill="url(#frame)" stroke="#535668"/>
    <path d="M207 31L236 15V264L207 282Z" fill="url(#mesh)"/>
    <path d="M217 32V265" stroke="currentColor" stroke-width="8" filter="url(#bloom)"/>
    <path d="M217 32V265" stroke="currentColor" stroke-width="3"/>
    ${has("board")?`<g transform="translate(222 68) scale(.43 1) skewY(-9)">${fan(0,0,29,"board")}${fan(0,72,29,"board")}${fan(0,144,29,"board")}</g>`:""}
    <rect x="16" y="34" width="176" height="246" rx="3" fill="#11121b" stroke="#363848"/>
    <rect x="24" y="42" width="160" height="23" fill="url(#mesh)" stroke="#353846"/>
    <path d="M25 73H141V170H25Z" fill="#1e1f2c" stroke="#454659"/>
    ${a(4, (i) => `<rect x="${109 + i * 8}" y="79" width="5" height="79" fill="url(#metal)" stroke="#606273"/>`)}
    <rect x="27" y="78" width="24" height="71" fill="url(#metal)"/><path d="M29 82L47 100M29 90L47 108" stroke="currentColor" stroke-width="3"/>
    <rect x="24" y="177" width="148" height="32" fill="url(#metal)" stroke="#515360"/>
    ${a(32, (i) => `<path d="M${27 + 4.4 * i} 183v8" stroke="#0d0e16" stroke-width="2"/>`)}
    <path d="M33 201H157" stroke="currentColor" stroke-width="2.8"/><path d="M24 224H182V272H24Z" fill="url(#frame)"/>
    <rect x="34" y="233" width="136" height="28" fill="url(#mesh)"/>
    <rect x="21" y="296" width="28" height="7" rx="2" fill="#080910"/><rect x="158" y="296" width="28" height="7" rx="2" fill="#080910"/>
    ${
      has("ring")
        ? `<path d="M80 119 C116 210 157 136 153 65 M88 112 C130 180 171 122 165 65" fill="none" stroke="#505362" stroke-width="8"/><path d="M80 119 C116 210 157 136 153 65 M88 112 C130 180 171 122 165 65" fill="none" stroke="#161722" stroke-width="5.5"/>
    <g ${attr("ring")}><circle cx="79" cy="116" r="27" fill="#090812" stroke="currentColor" stroke-width="7" filter="url(#bloom)"/><circle cx="79" cy="116" r="24" fill="#0d0e16" stroke="currentColor" stroke-width="4"/><circle cx="79" cy="116" r="20" stroke="currentColor" fill="none"/></g>
    <g ${attr("logo")}><circle cx="79" cy="116" r="17" fill="#0b0d13"/><text x="79" y="119.5" text-anchor="middle" fill="currentColor" font-family="Segoe UI" font-size="10" font-weight="800">NZXT</text></g>`
        : ""
    }
    </g>`,
        )
      : "";
  return `<svg viewBox="${tower ? "-75 -22 402 357" : "0 0 800 500"}" role="group" aria-label="Schéma des zones lumineuses">${defs}<rect x="-300" y="-100" width="1500" height="800" fill="url(#grid)"/>
    ${tower ? "" : `<path d="M-10 289 H808 M-10 463H808" stroke="#746b91" opacity=".18"/><ellipse cx="400" cy="393" rx="321" ry="50" fill="#020209" opacity=".38" filter="url(#halo)"/>${monitor}${keys}${mouse}${dock}`}
    ${pc}</svg>`;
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
