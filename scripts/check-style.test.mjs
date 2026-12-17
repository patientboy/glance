// Tests for scripts/check-style.mjs (npm run test:style). Each rule must catch what it claims.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { parseColor, composite, contrast, oklabDistance, checkStyle, checkSvgText, checkIconSources, checkNoHtml } from "./check-style.mjs";

// The WI-002 token values (04-ux-review.md UX-1), enough for every pair the script checks.
const TOKENS = `
:root {
  --bg: #0a0a0a; --panel: #171717; --card: #171717; --card-hover: #262626; --field: #262626;
  --raised: #404040; --border: rgba(255, 255, 255, 0.1); --border-strong: rgba(255, 255, 255, 0.16);
  --tint: rgba(255, 255, 255, 0.06); --tint-strong: rgba(255, 255, 255, 0.1);
  --text: #fafafa; --body: #d4d4d4; --muted: #a1a1a1; --faint: #525252; --offline: #737373;
  --primary: #e5e5e5; --primary-text: #171717; --accent: #fa3603;
  --ok: #67cd87; --ok-tint: rgba(103, 205, 135, 0.14); --warn: #f2b33d; --warn-tint: rgba(242, 179, 61, 0.14);
  --err: #f67082; --err-tint: rgba(246, 112, 130, 0.14); --on-err: #0a0a0a;
  --info: #7cb8ea; --info-tint: rgba(124, 184, 234, 0.14);
  --g0: #b0a0f2; --g1: #4fc6c6; --g2: #e19bd0; --g3: #b8c36a;
  --overlay: rgba(0, 0, 0, 0.6); --overlay-strong: rgba(0, 0, 0, 0.72); --on-overlay: #fafafa;
  --float: rgba(23, 23, 23, 0.88); --float-solid: rgba(23, 23, 23, 0.96); --shadow-color: rgba(0, 0, 0, 0.55);
  --radius: 12px;
  color: var(--text);
}
:root[data-theme="light"] {
  --bg: #ffffff; --panel: #ffffff; --card: #ffffff; --card-hover: #f3f3f3; --field: #f3f3f3; --raised: #ffffff;
  --border: #dedede; --border-strong: rgba(0, 0, 0, 0.18); --tint: rgba(0, 0, 0, 0.04); --tint-strong: rgba(0, 0, 0, 0.07);
  --text: #161616; --body: #2e2e2e; --muted: #555555; --faint: #b5b5b5; --offline: #8f8f8f;
  --primary: #000000; --primary-text: #ffffff; --accent: #fa3603;
  --ok: #12773d; --ok-tint: rgba(18, 119, 61, 0.12); --warn: #955e00; --warn-tint: rgba(149, 94, 0, 0.12);
  --err: #c30839; --err-tint: rgba(195, 8, 57, 0.12); --on-err: #ffffff;
  --info: #2b6ea1; --info-tint: rgba(43, 110, 161, 0.12);
  --g0: #6a4fb0; --g1: #087a7f; --g2: #95407f; --g3: #61660f;
  --overlay: rgba(0, 0, 0, 0.35); --float: rgba(255, 255, 255, 0.94); --float-solid: rgba(255, 255, 255, 0.97);
  --shadow-color: rgba(0, 0, 0, 0.12);
}
`;
const BASE = `${TOKENS}
:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
.tab.active::after { background: var(--accent); }
#drop-zone { border: 2px dashed var(--accent); }
@keyframes bell { from { box-shadow: inset 0 0 0 4px var(--accent); } }
#session { background: #000; }
.win-btn.close:hover { background: #c42b1c; color: #fff; }
.btn.primary { background: var(--primary); color: var(--primary-text); }
`;
const fails = (css, ts = []) => checkStyle(css, ts).failures;

test("contrast maths", () => {
  const white = parseColor("#ffffff"), black = parseColor("#000");
  assert.equal(contrast(black, white), 21);
  assert.equal(contrast(white, white), 1);
  assert.equal(contrast(parseColor("#fa3603"), white).toFixed(2), "3.75");
  // A translucent colour is composited first: 50% black over white is about #808080.
  const grey = composite(parseColor("rgba(0, 0, 0, 0.5)"), white);
  assert.equal(contrast(white, grey).toFixed(2), "3.98"); // #808080 on white, the known value
  assert.equal(contrast(parseColor("rgba(0, 0, 0, 0.5)"), white).toFixed(3), contrast(grey, white).toFixed(3));
  assert.ok(oklabDistance(white, black) > 0.99 && oklabDistance(white, black) < 1.01);
});

test("parses hex and rgba, rejects other forms", () => {
  assert.deepEqual(parseColor("#abc"), { r: 170, g: 187, b: 204, a: 1 });
  assert.deepEqual(parseColor("rgba(0, 0, 0, 0.35)"), { r: 0, g: 0, b: 0, a: 0.35 });
  assert.equal(parseColor("oklch(0.64 0.235 33)"), null);
  assert.equal(parseColor("red"), null);
});

test("passes the clean fixture", () => {
  assert.deepEqual(fails(BASE), []);
});

test("fails on non-hex token", () => {
  const f = fails(BASE.replace(":root {", ":root { --accent-x: oklch(0.64 0.235 33);"));
  assert.ok(f.some((x) => x.includes("--accent-x") && x.includes("not hex")), f.join("\n"));
});

test("fails on literal outside the token blocks", () => {
  const f = fails(`${BASE}\n.card { border-color: rgba(109, 139, 255, 0.2); }\n.x { color: white; }\n.y { background: #fff; }`);
  assert.equal(f.filter((x) => x.startsWith("literal:")).length, 3, f.join("\n"));
});

test("allowlisted literals pass only where listed", () => {
  assert.ok(fails(`${BASE}\n.other { background: #c42b1c; }`).some((x) => x.includes(".other")));
});

test("fails on literal colour in TypeScript", () => {
  const ts = [{ name: "src/x.ts", text: 'el.style.color = "#6d8bff";\nconst sel = "#tabs";\nctx.fillStyle = "rgba(1,2,3,0.5)";' }];
  assert.equal(fails(BASE, ts).length, 2);
  const ok = [{ name: "src/main.ts", text: 'g.fillStyle = "#000";' }];
  assert.deepEqual(fails(BASE, ok), []);
});

test("fails on accent text", () => {
  const f = fails(`${BASE}\nbutton.link { color: var(--accent); }`);
  assert.ok(f.some((x) => x.includes("used as text") && x.includes("button.link")), f.join("\n"));
});

test("fails on signal outside its roles", () => {
  const f = fails(`${BASE}\n.progress > div { background: var(--accent); }`);
  assert.ok(f.some((x) => x.includes("outside its roles")), f.join("\n"));
});

test("fails on --accent-2 and gradients", () => {
  const f = fails(`${BASE.replace(":root {", ":root { --accent-2: #4b5bd6;")}\n.b { background: linear-gradient(180deg, var(--accent), var(--accent-2)); }`);
  assert.ok(f.some((x) => x.includes("--accent-2 must not exist")));
  assert.ok(f.some((x) => x.includes("gradient")));
});

test("fails on low contrast", () => {
  // Today's Light --ok #1f9d68 is 3.45:1 on white.
  const f = fails(BASE.replace("--ok: #12773d", "--ok: #1f9d68"));
  assert.ok(f.some((x) => x.startsWith("contrast light: --ok on panel is 3.45")), f.join("\n"));
});

test("fails on low contrast in a rule pair", () => {
  const f = fails(`${BASE}\n.tag.x { color: var(--faint); background: var(--panel); }\n.tag.y { color: var(--muted); background: var(--raised); }`);
  assert.ok(f.some((x) => x.includes(".tag.y")), f.join("\n"));
  assert.ok(!f.some((x) => x.includes(".tag.x")), "decorative --faint is not gated");
});

test("fails when status colours are too close", () => {
  const f = fails(BASE.replace("--err: #c30839", "--err: #e7000b"));
  // Genome's destructive #e7000b is too close to signal in hue.
  assert.ok(f.some((x) => x.startsWith("distinct light: --accent and --err")), f.join("\n"));
});

test("fails on a second token block or a token set elsewhere", () => {
  const twice = fails(`${BASE}\n:root { --accent: #0047ff; --err: #fa3a10; }`);
  assert.ok(twice.some((x) => x.includes("declared 2 times")), twice.join("\n"));
  const media = fails(`${BASE}\n@media (min-width: 1px) { :root { --accent: #0047ff; } }`);
  assert.ok(media.some((x) => x.includes("--accent set outside")), media.join("\n"));
  const other = fails(`${BASE}\nbody { --err: #fa3a10; }`);
  assert.ok(other.some((x) => x.includes("--err set outside") && x.includes("body")), other.join("\n"));
});

test("fails on accent text written with spaces", () => {
  const f = fails(`${BASE}\nbutton.link { color: var( --accent ); }`);
  assert.ok(f.some((x) => x.includes("used as text") && x.includes("button.link")), f.join("\n"));
});

test("fails on missing token", () => {
  const f = fails(BASE.replace("--info: #7cb8ea;", ""));
  assert.ok(f.some((x) => x.includes("--info") && x.includes("missing")), f.join("\n"));
});

test("fails on external reference in icon source", () => {
  const clean = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><defs><g id="m"><rect width="9" height="9" fill="url(#g)"/></g></defs><use href="#m"/></svg>';
  assert.deepEqual(checkSvgText("clean.svg", clean), []);
  const bad = {
    image: '<svg><image href="file:///etc/hostname"/></svg>',
    href: '<svg><use href="https://example.com/a.svg#x"/></svg>',
    xlink: '<svg><use xlink:href="#x"/></svg>',
    script: "<svg><script>alert(1)</script></svg>",
    foreign: "<svg><foreignObject/></svg>",
    url: '<svg><rect fill="url(https://example.com/p.png)"/></svg>',
    importCss: "<svg><style>@import 'x.css';</style></svg>",
    text: "<svg><text>G</text></svg>",
    entity: '<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg>&x;</svg>',
  };
  for (const [k, svg] of Object.entries(bad)) assert.ok(checkSvgText(`${k}.svg`, svg).length > 0, k);

  // And the file walk finds them under src-tauri/icons/source and public.
  const root = mkdtempSync(join(tmpdir(), "check-style-"));
  try {
    mkdirSync(join(root, "src-tauri", "icons", "source"), { recursive: true });
    mkdirSync(join(root, "public"));
    writeFileSync(join(root, "src-tauri", "icons", "source", "icon.svg"), bad.image);
    writeFileSync(join(root, "public", "app-icon.svg"), clean);
    const res = checkIconSources(root);
    assert.deepEqual(res.files.sort(), ["public/app-icon.svg", "src-tauri/icons/source/icon.svg"]);
    // The image and its file:// href are both reported; the clean public file is not.
    assert.ok(res.failures.some((x) => /src-tauri\/icons\/source\/icon\.svg embeds an image/.test(x)), res.failures.join("\n"));
    assert.ok(res.failures.every((x) => x.includes("src-tauri/icons/source/icon.svg")), res.failures.join("\n"));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("group tokens: contrast and distinctness enforced (WI-005 UX-08)", () => {
  assert.deepEqual(fails(BASE), []);
  // The mockup's first Light olive is 0.072 from Light --ok: too close (D4).
  const olive = fails(BASE.replace("--g3: #61660f", "--g3: #5f6a12"));
  assert.ok(olive.some((x) => x.startsWith("distinct light: --ok and --g3")), olive.join("\n"));
  // Two groups the same hue.
  const twin = fails(BASE.replace("--g1: #4fc6c6", "--g1: #b0a0f2"));
  assert.ok(twin.some((x) => x.startsWith("distinct dark: --g0 and --g1")), twin.join("\n"));
  // A pale dot on a white card fails the 3:1 marker rule.
  const pale = fails(BASE.replace("--g2: #95407f", "--g2: #e8c4de"));
  assert.ok(pale.some((x) => x.startsWith("contrast light: --g2 on card")), pale.join("\n"));
  const gone = fails(BASE.replace("--g0: #6a4fb0; ", "").replace("--g0: #b0a0f2; ", ""));
  assert.ok(gone.some((x) => x.includes("--g0") && x.includes("missing")), gone.join("\n"));
});

test("workspace modules set HTML only from ICONS (WI-005 SEC-1)", () => {
  const file = (name, text) => [{ name, text }];
  const ok = [
    "icon.innerHTML = ICONS.star;",
    "b.innerHTML = ICONS[\"more\"];",
    "ic.innerHTML = iconFor(m.os);",
    "el.innerHTML = \"\";",
    "// el.innerHTML = name; is never done",
    "x.textContent = m.name;",
  ].join("\n");
  assert.deepEqual(checkNoHtml(file("src/wsview.ts", ok)), []);
  const bad = [
    "el.innerHTML = m.name;",
    "el.innerHTML = `<b>${g.name}</b>`;",
    "el.innerHTML += ICONS.star;",
    "el.innerHTML = ICONS.star + m.name;",
    "el.outerHTML = x;",
    "list.insertAdjacentHTML(\"beforeend\", row);",
    "document.write(q);",
    "range.createContextualFragment(html);",
    "new DOMParser().parseFromString(s, \"text/html\");",
    "el.innerHTML = ICONS[kind];",
    "el.setHTMLUnsafe(s);",
    "Document.parseHTMLUnsafe(s);",
    "el[\"innerHTML\"] = s;",
    "const k = \"inner\" + \"HTML\";",
  ];
  for (const name of ["src/machines.ts", "src/wsview.ts", "src/wsmenu.ts", "src/main.ts", "src/settings.ts"]) {
    const f = checkNoHtml(file(name, bad.join("\n")));
    assert.equal(f.length, bad.length, f.join("\n"));
  }
  // main.ts's fixed markup passes only as listed, with its reason (C-1).
  assert.deepEqual(
    checkNoHtml(file("src/main.ts", [
      "  $(\"login-icon\").innerHTML = iconFor(t.os ?? \"macos\");",
      "  setIcon: (e, os) => (e.innerHTML = iconFor(os ?? \"macos\")),",
      "  $(\"shortcuts-body\").innerHTML = html;",
    ].join("\n"))),
    [],
  );
  assert.equal(checkNoHtml(file("src/settings.ts", "$(\"shortcuts-body\").innerHTML = html;")).length, 1);
  // Files outside the list are not this rule's business.
  assert.deepEqual(checkNoHtml(file("src/diagui.ts", bad.join("\n"))), []);
  // And the gate runs it.
  assert.ok(checkStyle(BASE, file("src/wsmenu.ts", "b.innerHTML = label;")).failures.some((x) => x.startsWith("html: src/wsmenu.ts:1")));
});
