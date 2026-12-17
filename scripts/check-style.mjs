#!/usr/bin/env node
// Style gate for Glance (WI-002). Node built-ins only, no dependency.
//
//   node scripts/check-style.mjs        (npm run check:style)
//
// 1. Tokens: both token blocks in src/style.css parse; colour tokens are hex or rgba() only.
// 2. Contrast (WCAG 2.x) for every token pair in use, Dark and Light; alpha tints are composited
//    over the surface they sit on. Text 4.5:1, markers / icons / focus ring 3:1.
// 3. Signal (--accent) only in its roles: focus ring, active tab bar, drop-zone border, bell
//    flash. Never text. No --accent-2, no --accent-text, no gradients of signal or literals.
// 4. No colour literal outside the token blocks (src/style.css, src/*.ts) except the allowlist.
// 5. Status colours and signal at least 0.075 apart in OKLab, per theme.
// 6. Icon source SVGs (src-tauri/icons/source/**, public/*.svg) hold no external reference,
//    script, embedded image or text (SEC-3).
// 7. Group colours (WI-005, UX-08): --g0..--g3 are 3:1 markers on card, field, hover and the
//    selected fill, and 0.075 OKLab from signal, every status colour and each other (check 5).
// 8. The machines workspace modules set HTML only from icon constants (WI-005 SEC-1): no
//    innerHTML / outerHTML / insertAdjacentHTML / document.write built from data.
// Prints every pair and ratio; exits 1 on any failure.

import { readFileSync, readdirSync, existsSync, statSync } from "node:fs";
import { join, relative, resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

// ───────── Colour maths ─────────

/** Parses #rgb, #rgba, #rrggbb, #rrggbbaa, rgb() and rgba(); anything else is null. */
export function parseColor(str) {
  const s = String(str).trim().toLowerCase();
  let m = s.match(/^#([0-9a-f]{3,8})$/);
  if (m) {
    let h = m[1];
    if (h.length === 3 || h.length === 4) h = [...h].map((c) => c + c).join("");
    if (h.length !== 6 && h.length !== 8) return null;
    const n = (i) => parseInt(h.slice(i, i + 2), 16);
    return { r: n(0), g: n(2), b: n(4), a: h.length === 8 ? n(6) / 255 : 1 };
  }
  m = s.match(/^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*(?:,\s*([\d.]+%?)\s*)?\)$/);
  if (m) {
    let a = m[4] === undefined ? 1 : m[4].endsWith("%") ? parseFloat(m[4]) / 100 : parseFloat(m[4]);
    const c = [m[1], m[2], m[3]].map(Number);
    if (c.some((v) => v > 255) || a > 1) return null;
    return { r: c[0], g: c[1], b: c[2], a };
  }
  return null;
}

/** fg (possibly translucent) over an opaque bg. */
export function composite(fg, bg) {
  const a = fg.a;
  return { r: fg.r * a + bg.r * (1 - a), g: fg.g * a + bg.g * (1 - a), b: fg.b * a + bg.b * (1 - a), a: 1 };
}

const lin = (v) => {
  const c = v / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
};

export function luminance(c) {
  return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
}

/** WCAG contrast ratio; a translucent fg is composited over bg (bg must be opaque). */
export function contrast(fg, bg) {
  const f = fg.a < 1 ? composite(fg, bg) : fg;
  const l1 = luminance(f);
  const l2 = luminance(bg);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

export function toOklab(c) {
  const r = lin(c.r), g = lin(c.g), b = lin(c.b);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return {
    L: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    a: 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    b: 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  };
}

export function oklabDistance(c1, c2) {
  const p = toOklab(c1), q = toOklab(c2);
  return Math.hypot(p.L - q.L, p.a - q.a, p.b - q.b);
}

// ───────── A small CSS parser (enough for style.css: rules, @media, @keyframes) ─────────

/** Replaces comments with spaces, keeping offsets and newlines. */
function stripComments(css) {
  return css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " "));
}

/** Index of the first of `chars` at paren depth 0 outside quotes, from i; -1 if none. */
function findTop(src, i, end, chars) {
  let depth = 0, quote = null;
  for (; i < end; i++) {
    const ch = src[i];
    if (quote) {
      if (ch === "\\") i++;
      else if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === "(") depth++;
    else if (ch === ")") depth--;
    else if (depth === 0 && chars.includes(ch)) return i;
  }
  return -1;
}

/** Index of the "}" matching the "{" at `open`. */
function matchBrace(src, open, end) {
  let depth = 0, quote = null;
  for (let i = open; i < end; i++) {
    const ch = src[i];
    if (quote) {
      if (ch === "\\") i++;
      else if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === "{") depth++;
    else if (ch === "}" && --depth === 0) return i;
  }
  throw new Error(`unbalanced "{" at offset ${open}`);
}

/**
 * Returns [{ selector, context: [at-rule preludes], decls: [{ prop, value, line }] }].
 * `where` is the readable location: context and selector joined by " » ".
 */
export function parseCss(css) {
  const src = stripComments(css);
  const lineAt = (off) => src.slice(0, off).split("\n").length;
  const rules = [];
  const walk = (start, end, context) => {
    let i = start;
    while (i < end) {
      const j = findTop(src, i, end, "{;}");
      if (j < 0) {
        if (src.slice(i, end).trim()) throw new Error(`stray text at line ${lineAt(i)}`);
        return;
      }
      const prelude = src.slice(i, j).trim().replace(/\s+/g, " ");
      if (src[j] !== "{") {
        if (prelude) rules.push({ selector: prelude, context, where: [...context, prelude].join(" » "), decls: [], line: lineAt(i) });
        i = j + 1;
        continue;
      }
      const k = matchBrace(src, j, end);
      if (prelude.startsWith("@")) {
        walk(j + 1, k, [...context, prelude]);
      } else {
        const decls = [];
        let p = j + 1;
        while (p < k) {
          let q = findTop(src, p, k, ";");
          if (q < 0) q = k;
          const text = src.slice(p, q);
          const colon = text.indexOf(":");
          if (text.trim() && colon > 0) {
            const lead = text.length - text.trimStart().length;
            decls.push({
              prop: text.slice(0, colon).trim().toLowerCase(),
              value: text.slice(colon + 1).trim().replace(/\s*!important$/, ""),
              line: lineAt(p + lead),
            });
          }
          p = q + 1;
        }
        rules.push({ selector: prelude, context, where: [...context, prelude].join(" » "), decls, line: lineAt(j) });
      }
      i = k + 1;
    }
  };
  walk(0, src.length, []);
  return rules;
}

// ───────── Rules and allowlists ─────────

const DARK_SEL = ":root";
const LIGHT_SEL = ':root[data-theme="light"]';

/** Colour literals allowed outside the token blocks, each with its reason (FR-5). */
export const CSS_LITERAL_ALLOW = [
  { where: "#session", prop: "background", reason: "the remote screen's own black, not a theme colour" },
  { where: "#touch-cursor.default", prop: "background-image", reason: "the local cursor image (white arrow, black edge)" },
  { where: ".win-btn.close:hover", prop: "background", reason: "Windows close-hover red #c42b1c (platform convention)" },
  { where: ".win-btn.close:hover", prop: "color", reason: "white glyph on the Windows close-hover red (platform convention)" },
];
export const TS_LITERAL_ALLOW = [
  { file: "main.ts", pattern: /fillStyle\s*=\s*"#000"/, reason: "canvas cleared to the remote screen's black" },
  { file: "main.ts", pattern: /fillStyle\s*=\s*`rgb\(\$\{dv\.getUint8/, reason: "a pixel colour sent by the remote server" },
];

/** Where the signal colour may appear (FR-2, UX-2). Any outline* (the focus ring) is allowed too. */
export const SIGNAL_ALLOW = [
  { where: ".tab.active::after", prop: "background", reason: "active tab marker" },
  { where: "#drop-zone", prop: "border", reason: "the live drop target" },
  { where: "@keyframes bell » from", prop: "box-shadow", reason: "remote bell flash" },
];

const NAMED = "aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgray darkgreen darkgrey darkorange darkred darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue firebrick forestgreen fuchsia gainsboro gold goldenrod gray grey green greenyellow honeydew hotpink indianred indigo ivory khaki lavender lawngreen lightblue lightcoral lightgray lightgreen lightgrey lightpink lightyellow lime limegreen linen magenta maroon midnightblue mintcream mistyrose navy oldlace olive orange orangered orchid palegreen pink plum powderblue purple rebeccapurple red rosybrown royalblue salmon sandybrown seagreen silver skyblue slateblue slategray snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen".split(" ");
const LITERAL_RE = new RegExp(
  String.raw`#[0-9a-fA-F]{3,8}(?![\w-])|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(|\b(?:${NAMED.join("|")})\b`,
  "i",
);
const TS_LITERAL_RE = /(?:["'`]|[:(,]\s*)#[0-9a-fA-F]{3,8}(?![\w-])|\b(?:rgba?|hsla?|hwb|oklab|oklch)\(/i;

/** Categorical group colours (WI-005, UX-08). */
export const GROUP_TOKENS = ["g0", "g1", "g2", "g3"];

/** Pairs every theme must meet; [fg, bg, min, note]. A bg may be "tok/over" = tok composited over `over`. */
const TEXT = 4.5, NONTEXT = 3;
const HAND_PAIRS = [
  ...["text", "body", "muted"].flatMap((f) => ["bg", "panel", "card", "field"].map((b) => [f, b, TEXT, "text"])),
  ["text", "tint-strong/panel", TEXT, "selected tab, toggles"],
  ["muted", "tint-strong/panel", TEXT, "hover"],
  ["muted", "tint/card", TEXT, "tags, card icons"],
  ["text", "card-hover", TEXT, "hovered card"],
  ["text", "raised", TEXT, "selected segment"],
  ["primary-text", "primary", TEXT, "primary button, latched modifier"],
  ["on-err", "err", TEXT, "destructive button"],
  ...["ok", "warn", "err", "info"].flatMap((s) => [
    [s, "panel", TEXT, "status text"],
    [s, "field", TEXT, "status text"],
    [s, `${s}-tint/panel`, TEXT, "status on its own tint"],
    [s, `${s}-tint/bg`, TEXT, "status on its own tint (banner)"],
    ["text", `${s}-tint/bg`, TEXT, "words on a status tint"],
    ["text", `${s}-tint/panel`, TEXT, "words on a status tint"],
  ]),
  ["text", "float/#ffffff", TEXT, "toolbar over a white remote screen"],
  ["text", "float/#000000", TEXT, "toolbar over a black remote screen"],
  ["muted", "float/#ffffff", TEXT, "toolbar over a white remote screen"],
  ["muted", "float/#000000", TEXT, "toolbar over a black remote screen"],
  ["on-overlay", "overlay-strong/#ffffff", TEXT, "drop zone over a white remote screen"],
  ["on-overlay", "overlay-strong/#000000", TEXT, "drop zone over a black remote screen"],
  ...["bg", "panel", "card", "field", "tint-strong/panel", "float/#ffffff", "float/#000000"].map((b) => ["accent", b, NONTEXT, "signal: ring, marker"]),
  ["ok", "card", NONTEXT, "online dot"],
  ...GROUP_TOKENS.flatMap((g) =>
    ["card", "panel", "field", "card-hover", "tint-strong/panel"].map((b) => [g, b, NONTEXT, "group colour marker (UX-08)"]),
  ),
  ["offline", "card", NONTEXT, "offline dot"],
  ["primary", "panel", NONTEXT, "primary button edge"],
  ["err", "panel", NONTEXT, "destructive button edge"],
];
const DECORATIVE = new Set(["faint"]); // separators only, never text: reported, not gated

const SVG_RULES = [
  [/<image\b/i, "embeds an image (<image>)"],
  [/<text\b/i, "uses <text> (the rasteriser has no fonts)"],
  [/<script\b/i, "contains <script>"],
  [/<foreignObject\b/i, "contains <foreignObject>"],
  [/xlink:href\s*=/i, "uses xlink:href"],
  [/(?<![\w:-])href\s*=\s*(?!["']#)/i, "href to something other than #fragment"],
  [/url\(\s*(?!["']?#)/i, "url() to something other than #fragment"],
  [/@import/i, "uses @import"],
  [/<!(?:ENTITY|DOCTYPE)\b/i, "declares a DOCTYPE or ENTITY"],
];

// ───────── Checks ─────────

/** Reads tokens from the two blocks. Returns { dark, light, failures }. */
export function readTokens(rules) {
  const failures = [];
  const block = (sel) => rules.find((r) => r.context.length === 0 && r.selector === sel);
  const dark = {}, light = {};
  for (const [sel, into] of [[DARK_SEL, dark], [LIGHT_SEL, light]]) {
    const r = block(sel);
    if (!r) {
      failures.push(`tokens: no "${sel} { }" block`);
      continue;
    }
    for (const d of r.decls) {
      if (!d.prop.startsWith("--")) continue;
      const name = d.prop.slice(2);
      if (/^-?[\d.]+(px|rem|em|%|s|ms)?$/.test(d.value)) continue; // a length, not a colour
      const c = parseColor(d.value);
      if (!c) failures.push(`tokens: ${sel} --${name}: "${d.value}" is not hex or rgba() (line ${d.line})`);
      else into[name] = c;
    }
  }
  // Tokens are set in exactly these two blocks: a second block, a token block inside an at-rule,
  // or a custom property anywhere else would override what this script checks (review R-1).
  for (const sel of [DARK_SEL, LIGHT_SEL]) {
    const n = rules.filter((r) => r.selector === sel).length;
    if (n > 1) failures.push(`tokens: "${sel}" is declared ${n} times; keep one block`);
  }
  for (const r of rules) {
    if (r.context.length === 0 && (r.selector === DARK_SEL || r.selector === LIGHT_SEL)) continue;
    for (const d of r.decls)
      if (d.prop.startsWith("--")) failures.push(`tokens: ${d.prop} set outside the token blocks at ${r.where} (line ${d.line})`);
  }
  for (const banned of ["accent-2", "accent-text"])
    if (banned in dark || banned in light) failures.push(`tokens: --${banned} must not exist (FR-2)`);
  return { dark, light: { ...dark, ...light }, failures };
}

function resolveSurface(theme, spec) {
  const [tok, over] = spec.split("/");
  const c = tok.startsWith("#") ? parseColor(tok) : theme[tok];
  if (!c) return null;
  if (c.a >= 1) return c;
  const base = over ? (over.startsWith("#") ? parseColor(over) : resolveSurface(theme, over)) : theme.panel;
  return base ? composite(c, base) : null;
}

const varOf = (value) => {
  const m = String(value).trim().match(/^var\(--([\w-]+)\)$/);
  return m ? m[1] : null;
};

/** Pairs from rules that set both `color` and `background` to a single token. */
export function rulePairs(rules) {
  const out = [];
  for (const r of rules) {
    if (r.context.length === 0 && (r.selector === DARK_SEL || r.selector === LIGHT_SEL)) continue;
    const fg = r.decls.find((d) => d.prop === "color");
    const bg = r.decls.find((d) => d.prop === "background" || d.prop === "background-color");
    const f = fg && varOf(fg.value), b = bg && varOf(bg.value);
    if (f && b && !DECORATIVE.has(f)) out.push([f, b, TEXT, r.where]);
  }
  return out;
}

export function checkContrast(themes, rules) {
  const failures = [], rows = [];
  const pairs = [...HAND_PAIRS, ...rulePairs(rules)];
  for (const [themeName, theme] of Object.entries(themes)) {
    for (const [f, bSpec, min, note] of pairs) {
      const fg = theme[f];
      // A translucent surface from a rule sits on bg or panel: check both, keep the worse.
      const specs = bSpec.includes("/") || !theme[bSpec] || theme[bSpec].a >= 1 ? [bSpec] : [`${bSpec}/bg`, `${bSpec}/panel`];
      for (const spec of specs) {
        const bg = resolveSurface(theme, spec);
        if (!fg || !bg) {
          failures.push(`contrast ${themeName}: --${f} on ${spec}: token missing (${note})`);
          continue;
        }
        const ratio = contrast(fg, bg);
        const ok = ratio >= min - 1e-9;
        rows.push({ theme: themeName, pair: `--${f} on ${spec}`, ratio, min, ok, note });
        if (!ok) failures.push(`contrast ${themeName}: --${f} on ${spec} is ${ratio.toFixed(2)}:1, needs ${min}:1 (${note})`);
      }
    }
    for (const d of DECORATIVE)
      if (theme[d]) rows.push({ theme: themeName, pair: `--${d} on panel`, ratio: contrast(theme[d], theme.panel), min: 0, ok: true, note: "decorative separator, not gated" });
  }
  return { failures, rows };
}

const ACCENT_RE = /var\(\s*--accent\s*[,)]/;

export function checkSignal(rules) {
  const failures = [];
  for (const r of rules) {
    const isTokenBlock = r.context.length === 0 && (r.selector === DARK_SEL || r.selector === LIGHT_SEL);
    for (const d of r.decls) {
      const v = d.value;
      if (/--accent-2\b|--accent-text\b/.test(v) || /^--accent-(2|text)$/.test(d.prop))
        failures.push(`signal: --accent-2/--accent-text used at ${r.where} (line ${d.line})`);
      if (/gradient\(/i.test(v) && (ACCENT_RE.test(v) || LITERAL_RE.test(v)))
        failures.push(`signal: gradient of signal or literal colours at ${r.where} (line ${d.line})`);
      if (!ACCENT_RE.test(v)) continue;
      if (isTokenBlock) {
        failures.push(`signal: token ${d.prop} refers to --accent (line ${d.line})`);
        continue;
      }
      if (/^outline(-color)?$|^outline$/.test(d.prop)) continue;
      if (SIGNAL_ALLOW.some((a) => a.where === r.where && a.prop === d.prop)) continue;
      const asText = /^(color|-webkit-text-fill-color|text-decoration(-color)?|caret-color|text-shadow|-webkit-text-stroke(-color)?)$/.test(d.prop);
      failures.push(`signal: ${asText ? "used as text" : "outside its roles"}: ${r.where} { ${d.prop}: ${v} } (line ${d.line})`);
    }
  }
  return failures;
}

export function checkCssLiterals(rules) {
  const failures = [];
  for (const r of rules) {
    if (r.context.length === 0 && (r.selector === DARK_SEL || r.selector === LIGHT_SEL)) continue;
    for (const d of r.decls) {
      if (d.prop.startsWith("--")) {
        failures.push(`literal: token ${d.prop} defined outside the token blocks at ${r.where} (line ${d.line})`);
        continue;
      }
      if (!LITERAL_RE.test(d.value)) continue;
      if (CSS_LITERAL_ALLOW.some((a) => a.where === r.where && a.prop === d.prop)) continue;
      failures.push(`literal: ${r.where} { ${d.prop}: ${d.value} } (line ${d.line}); use a token`);
    }
  }
  return failures;
}

/** files: [{ name, text }] */
export function checkTsLiterals(files) {
  const failures = [];
  for (const { name, text } of files) {
    text.split(/\r?\n/).forEach((line, i) => {
      if (/^\s*(\/\/|\*)/.test(line) || !TS_LITERAL_RE.test(line)) return;
      if (TS_LITERAL_ALLOW.some((a) => name.endsWith(a.file) && a.pattern.test(line))) return;
      failures.push(`literal: ${name}:${i + 1}: ${line.trim().slice(0, 100)}; use a token`);
    });
  }
  return failures;
}

export function checkDistinct(themes, floor = 0.075) {
  const failures = [], rows = [];
  const names = ["accent", "ok", "warn", "err", "info", ...GROUP_TOKENS];
  for (const [themeName, theme] of Object.entries(themes)) {
    for (let i = 0; i < names.length; i++)
      for (let j = i + 1; j < names.length; j++) {
        const a = theme[names[i]], b = theme[names[j]];
        if (!a || !b) {
          failures.push(`distinct ${themeName}: --${names[i]} or --${names[j]} missing`);
          continue;
        }
        const d = oklabDistance(a, b);
        rows.push({ theme: themeName, pair: `--${names[i]} / --${names[j]}`, d, ok: d >= floor });
        if (d < floor) failures.push(`distinct ${themeName}: --${names[i]} and --${names[j]} are ${d.toFixed(3)} apart in OKLab, need ${floor}`);
      }
  }
  return { failures, rows };
}

/** The workspace modules (WI-005 SEC-1): data reaches the DOM only as text or attributes. */
export const NO_HTML_FILES = ["src/machines.ts", "src/wsview.ts", "src/wsmenu.ts", "src/main.ts", "src/settings.ts"];
// Sinks, also the newer setHTMLUnsafe/parseHTMLUnsafe, and the name of one built from strings
// (e[k] with k = "inner" + "HTML") (WI-005 C-1).
const HTML_SINK_RE =
  /\binnerHTML\b|\bouterHTML\b|\binsertAdjacentHTML\b|\bdocument\.write(ln)?\b|\bcreateContextualFragment\b|\bDOMParser\b|\bsrcdoc\b|\bsetHTMLUnsafe\b|\bparseHTMLUnsafe\b|["'`](inner|outer)?HTML["'`]|["'`](inner|outer)["'`]/;
/** The only right-hand sides allowed: an icon constant, iconFor(...), or "". */
const HTML_OK_RE =
  /^\s*\(?[\w$.\[\]()"-]*\.innerHTML\s*=\s*(ICONS\.\w+|ICONS\[\s*"[\w-]+"\s*\]|iconFor\([^()]*\)|"")\)?\s*[;,]?\s*(\/\/.*)?$|^\s*\w+: \(\w+, \w+\) => \(\w+\.innerHTML = iconFor\([^()]*\)\),$/;
/** Fixed markup in main.ts, each with why it is safe: [file, start of the trimmed line, reason]. */
export const HTML_ALLOW = [
  ["src/main.ts", "b.innerHTML = `<span class=\"tab-icon\">${icon}</span>", "tab strip: fixed markup and icon constants; the name is set with textContent"],
  ["src/main.ts", "$(\"shortcuts-body\").innerHTML = html;", "Shortcuts: fixed words and key names, no stored data"],
];

/** files: [{ name, text }]; only NO_HTML_FILES are looked at. */
export function checkNoHtml(files) {
  const failures = [];
  for (const { name, text } of files) {
    if (!NO_HTML_FILES.includes(name)) continue;
    text.split(/\r?\n/).forEach((line, i) => {
      if (/^\s*(\/\/|\*)/.test(line) || !HTML_SINK_RE.test(line)) return;
      if (HTML_OK_RE.test(line)) return;
      if (HTML_ALLOW.some(([f, start]) => f === name && line.trim().startsWith(start))) return;
      failures.push(`html: ${name}:${i + 1}: ${line.trim().slice(0, 100)}; set text with textContent, HTML only from ICONS`);
    });
  }
  return failures;
}

/** SEC-3: problems in one SVG's text. */
export function checkSvgText(name, text) {
  return SVG_RULES.filter(([re]) => re.test(text)).map(([, why]) => `icon source: ${name} ${why}`);
}

function listSvgs(dir, recursive) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) return recursive ? listSvgs(p, true) : [];
    return /\.svg$/i.test(n) ? [p] : [];
  });
}

export function checkIconSources(root) {
  const files = [...listSvgs(join(root, "src-tauri", "icons", "source"), true), ...listSvgs(join(root, "public"), false)];
  return {
    files: files.map((f) => relative(root, f).replace(/\\/g, "/")),
    failures: files.flatMap((f) => checkSvgText(relative(root, f).replace(/\\/g, "/"), readFileSync(f, "utf8"))),
  };
}

/** Runs every check over a CSS string and TS files. */
export function checkStyle(css, tsFiles = []) {
  let rules;
  try {
    rules = parseCss(css);
  } catch (e) {
    return { failures: [`parse: ${e.message}`], contrast: [], distinct: [] };
  }
  const tokens = readTokens(rules);
  const themes = { dark: tokens.dark, light: tokens.light };
  const c = checkContrast(themes, rules);
  const d = checkDistinct(themes);
  return {
    failures: [...tokens.failures, ...c.failures, ...checkSignal(rules), ...checkCssLiterals(rules), ...checkTsLiterals(tsFiles), ...checkNoHtml(tsFiles), ...d.failures],
    contrast: c.rows,
    distinct: d.rows,
  };
}

export function run(root) {
  const css = readFileSync(join(root, "src", "style.css"), "utf8");
  const srcDir = join(root, "src");
  const tsFiles = readdirSync(srcDir)
    .filter((n) => /\.ts$/.test(n))
    .map((n) => ({ name: `src/${n}`, text: readFileSync(join(srcDir, n), "utf8") }));
  const res = checkStyle(css, tsFiles);
  const icons = checkIconSources(root);
  return { ...res, icons: icons.files, failures: [...res.failures, ...icons.failures] };
}

const isMain = process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const res = run(root);
  const pad = (s, n) => String(s).padEnd(n);
  console.log("Contrast (ratio : 1)");
  for (const r of res.contrast)
    console.log(`  ${r.ok ? "ok  " : "FAIL"} ${pad(r.theme, 6)} ${pad(r.pair, 34)} ${pad(r.ratio.toFixed(2), 6)} ${r.min ? `min ${r.min}` : "      "}  ${r.note}`);
  console.log("Distinctness (OKLab, floor 0.075)");
  for (const r of res.distinct) console.log(`  ${r.ok ? "ok  " : "FAIL"} ${pad(r.theme, 6)} ${pad(r.pair, 20)} ${r.d.toFixed(3)}`);
  console.log(`Icon sources checked: ${res.icons.length ? res.icons.join(", ") : "none"}`);
  if (res.failures.length) {
    console.log(`\n${res.failures.length} failure(s):`);
    for (const f of res.failures) console.log(`  ${f}`);
    process.exit(1);
  }
  console.log("\ncheck:style passed: contrast, signal roles, literals, distinctness, icon sources, workspace HTML.");
}
