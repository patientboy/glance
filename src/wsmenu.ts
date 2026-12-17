// Menus for the machines workspace (WI-005, FR-12, FR-13): one primitive for the machine ⋯ menu,
// the group menu, the phone scope menu, the Groups ▸ submenu and the static app menu. Keys:
// arrows, Home/End, Escape, Tab, ArrowRight/Left for the submenu. Closing gives focus back to
// where the menu came from (an item, not its ⋯, UX-6).
//
// Text reaches the DOM only through textContent and attributes; HTML only from ICONS (SEC-1,
// enforced by `npm run check:style`).

const svg = (body: string, w = 2) =>
  `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" stroke-width="${w}">${body}</svg>`;

/** Inline icons (24 grid, stroke 2, originals in the app's style). Fixed markup, never data. */
export const ICONS = {
  laptop: svg('<rect x="4" y="4.5" width="16" height="11" rx="2"/><line x1="2" y1="19.5" x2="22" y2="19.5"/>'),
  desktop: svg('<rect x="3" y="4" width="18" height="12" rx="2"/><line x1="12" y1="16" x2="12" y2="20"/><line x1="8" y1="20" x2="16" y2="20"/>'),
  server: svg('<rect x="4" y="3.5" width="16" height="7.5" rx="2"/><rect x="4" y="13" width="16" height="7.5" rx="2"/><path d="M8 7.25h.01M8 16.75h.01"/>'),
  phone: svg('<rect x="6.5" y="2.5" width="11" height="19" rx="2.5"/><path d="M12 18h.01"/>'),
  sync: svg('<path d="M19.5 10.5A7.5 7.5 0 0 0 6.2 6.8L4.5 8.5"/><path d="M4.5 4v4.5H9"/><path d="M4.5 13.5a7.5 7.5 0 0 0 13.3 3.7l1.7-1.7"/><path d="M19.5 20v-4.5H15"/>'),
  warn: svg('<path d="M10.9 4.91Q12 3 13.1 4.91L20.4 17.59Q21.5 19.5 19.3 19.5L4.7 19.5Q2.5 19.5 3.6 17.59Z"/><line x1="12" y1="9.5" x2="12" y2="13"/><path d="M12 16.5h.01"/>'),
  star: svg('<path d="M12 3.5l2.6 5.3 5.8.8-4.2 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.2-4.1 5.8-.8Z"/>', 1.8),
  more: svg('<path d="M5.5 12h.01M12 12h.01M18.5 12h.01"/>', 3),
  plus: svg('<line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>'),
  all: svg('<rect x="3.5" y="4" width="17" height="16" rx="2.5"/><line x1="3.5" y1="9.5" x2="20.5" y2="9.5"/><line x1="3.5" y1="14.5" x2="20.5" y2="14.5"/>'),
  clock: svg('<circle cx="12" cy="12" r="8.5"/><polyline points="12,7.5 12,12 15,14"/>'),
  online: svg('<circle cx="12" cy="12" r="3"/><path d="M6.3 17.7a8 8 0 0 1 0-11.4M17.7 6.3a8 8 0 0 1 0 11.4"/>'),
  tag: svg('<path d="M3.5 4.5v7.1l8.9 8.9 8.1-8.1-8.9-8.9H4.5a1 1 0 0 0-1 1Z"/><path d="M8 8h.01"/>', 2.4),
  check: svg('<polyline points="5,12.5 10,17 19,7"/>', 2.4),
  chev: svg('<polyline points="9,6 15,12 9,18"/>'),
  down: svg('<polyline points="6,9 12,15 18,9"/>'),
};

/** The machine icon for an OS string from Tailscale (or a saved one). */
export function iconFor(os = ""): string {
  const o = os.toLowerCase();
  if (o === "macos") return ICONS.laptop;
  if (o === "windows") return ICONS.desktop;
  if (o === "ios" || o === "android") return ICONS.phone;
  if (o) return ICONS.server;
  return ICONS.desktop;
}

export type Item =
  | {
      label: string;
      act?: () => void;
      /** A submenu (Groups ▸), built when opened. */
      sub?: () => Item[];
      /** A check item (menuitemcheckbox). */
      checked?: boolean;
      /** A group colour dot (0-3). */
      dot?: number;
      danger?: boolean;
      /** The default action (bold). */
      def?: boolean;
      /** Shortcut or count shown at the right (only real shortcuts, UX-4). */
      hint?: string;
    }
  | "-"
  | null
  | false
  | undefined;

type Open = { el: HTMLElement; anchor: HTMLElement; back: HTMLElement | null; dynamic: boolean };
/** Open menus, outermost first (at most a menu and its submenu). */
const stack: Open[] = [];

/** True while a workspace or app menu is open (main.ts's session keys check this). */
export const anyMenuOpen = () => stack.length > 0;

const itemsOf = (m: HTMLElement) =>
  [...m.querySelectorAll<HTMLElement>(".menu-item")].filter((x) => !x.classList.contains("hidden") && x.closest(".menu") === m);

function closeFrom(level: number) {
  while (stack.length > level) {
    const o = stack.pop()!;
    if (o.dynamic) o.el.remove();
    else o.el.classList.add("hidden");
    if (o.anchor.hasAttribute("aria-expanded")) o.anchor.setAttribute("aria-expanded", "false");
  }
}

/** Closes every menu; `focusBack` gives focus to where the outer menu came from. */
export function closeMenus(focusBack = true) {
  const back = stack[0]?.back ?? null;
  closeFrom(0);
  if (focusBack && back?.isConnected) back.focus({ preventScroll: true });
}

function place(el: HTMLElement, anchor: HTMLElement, level: number, at?: { x: number; y: number }) {
  const w = el.offsetWidth;
  const h = el.offsetHeight;
  let top: number;
  let left: number;
  if (at) {
    top = at.y;
    left = at.x;
  } else {
    const r = anchor.getBoundingClientRect();
    top = level ? r.top - 5 : r.bottom + 4;
    left = level ? (r.right + w + 4 > innerWidth ? r.left - w - 2 : r.right + 2) : r.right - w;
  }
  el.style.top = `${Math.max(8, Math.min(top, innerHeight - h - 8))}px`;
  el.style.left = `${Math.max(8, Math.min(left, innerWidth - w - 8))}px`;
}

function wireKeys(el: HTMLElement) {
  if (el.dataset.wired) return;
  el.dataset.wired = "1";
  el.addEventListener("keydown", (e) => {
    const level = stack.findIndex((o) => o.el === el);
    if (level < 0) return;
    const its = itemsOf(el);
    const i = its.indexOf(document.activeElement as HTMLElement);
    const n = its.length;
    let j: number | null = null;
    if (e.key === "ArrowDown") j = (i + 1) % n;
    else if (e.key === "ArrowUp") j = i < 0 ? n - 1 : (i - 1 + n) % n;
    else if (e.key === "Home") j = 0;
    else if (e.key === "End") j = n - 1;
    else if (e.key === "ArrowRight" && its[i]?.getAttribute("aria-haspopup") === "menu") {
      e.preventDefault();
      its[i].click();
      return;
    } else if (e.key === "Escape" || (e.key === "ArrowLeft" && level > 0)) {
      e.preventDefault();
      e.stopPropagation();
      if (level > 0) {
        const anchor = stack[level].anchor;
        closeFrom(level);
        anchor.focus();
      } else closeMenus(true);
      return;
    } else if (e.key === "Tab") {
      e.preventDefault();
      closeMenus(true);
      return;
    } else return;
    e.preventDefault();
    if (n) its[j].focus();
  });
}

/** Shows a menu element (dynamic or the static app menu) at a level. */
function show(el: HTMLElement, anchor: HTMLElement, o: { level: number; fromKeyboard: boolean; back: HTMLElement | null; dynamic: boolean; at?: { x: number; y: number } }) {
  closeFrom(o.level);
  if (o.level === 0) closeFrom(0);
  wireKeys(el);
  if (o.dynamic) document.body.append(el);
  el.classList.remove("hidden");
  stack.push({ el, anchor, back: o.back, dynamic: o.dynamic });
  place(el, anchor, o.level, o.at);
  if (anchor.hasAttribute("aria-haspopup")) anchor.setAttribute("aria-expanded", "true");
  const first = itemsOf(el)[0];
  if (o.fromKeyboard || o.level > 0) first?.focus({ preventScroll: true });
  else {
    el.tabIndex = -1;
    el.focus({ preventScroll: true });
  }
}

/**
 * Opens a menu of `items` under `anchor` (or at a pointer position). `back` gets focus when it
 * closes without an action, and before an action runs (so a dialog it opens returns there).
 */
export function openMenu(
  anchor: HTMLElement,
  items: Item[],
  o: { label: string; fromKeyboard?: boolean; back?: HTMLElement | null; level?: number; at?: { x: number; y: number } },
) {
  const level = o.level ?? 0;
  const back = o.back ?? anchor;
  const menu = document.createElement("div");
  menu.className = "menu";
  menu.setAttribute("role", "menu");
  menu.setAttribute("aria-label", o.label);
  const list = items.filter((x): x is Exclude<Item, null | false | undefined> => !!x);
  // No separator first, last or twice in a row.
  const clean = list.filter((x, i) => x !== "-" || (i > 0 && i < list.length - 1 && list[i - 1] !== "-"));
  if (clean.some((x) => x !== "-" && (x.checked !== undefined || x.dot !== undefined))) menu.classList.add("has-mk");
  for (const x of clean) {
    if (x === "-") {
      const s = document.createElement("div");
      s.className = "menu-sep";
      s.setAttribute("role", "separator");
      menu.append(s);
      continue;
    }
    const b = document.createElement("button");
    b.type = "button";
    b.className = "menu-item" + (x.def ? " def" : "") + (x.danger ? " danger" : "");
    b.tabIndex = -1;
    b.setAttribute("role", x.checked !== undefined ? "menuitemcheckbox" : "menuitem");
    if (x.checked !== undefined) b.setAttribute("aria-checked", String(x.checked));
    const mk = document.createElement("span");
    mk.className = "mk";
    if (x.checked) {
      mk.innerHTML = ICONS.check;
    } else if (x.dot !== undefined) {
      const d = document.createElement("i");
      d.className = `gdot g${x.dot % 4}`;
      mk.append(d);
    }
    const t = document.createElement("span");
    t.className = "mi-label";
    t.textContent = x.label;
    b.append(mk, t);
    if (x.hint) {
      const k = document.createElement("span");
      k.className = "kk";
      k.textContent = x.hint;
      b.append(k);
    }
    if (x.sub) {
      b.setAttribute("aria-haspopup", "menu");
      b.setAttribute("aria-expanded", "false");
      const c = document.createElement("span");
      c.className = "chev";
      c.innerHTML = ICONS.chev;
      b.append(c);
    }
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      if (x.sub) {
        openMenu(b, x.sub(), { label: x.label, level: level + 1, back, fromKeyboard: true });
        return;
      }
      closeMenus(true);
      x.act?.();
    });
    // Pointing at another item closes an open submenu.
    b.addEventListener("pointerenter", () => {
      if (!x.sub && stack.length > level + 1) closeFrom(level + 1);
    });
    menu.append(b);
  }
  show(menu, anchor, { level, fromKeyboard: !!o.fromKeyboard, back, dynamic: true, at: o.at });
}

/** The static app menu (index.html `#app-menu`) on its ☰ button (UX-4). */
export function initAppMenu(button: HTMLElement, menu: HTMLElement) {
  button.addEventListener("click", (e) => {
    if (stack[0]?.el === menu) {
      closeMenus(true);
      return;
    }
    show(menu, button, { level: 0, fromKeyboard: e.detail === 0, back: button, dynamic: false });
  });
  // Any item closes it first, focus back on the button, before the item's own listeners
  // (data-settings, data-guide, data-ext) run: capture phase, so dialogs return focus there (UX-6).
  menu.addEventListener(
    "click",
    (e) => {
      if ((e.target as HTMLElement).closest(".menu-item")) closeMenus(true);
    },
    true,
  );
}

// A press outside every open menu closes them, without moving focus.
document.addEventListener(
  "pointerdown",
  (e) => {
    if (!stack.length) return;
    const t = e.target as HTMLElement;
    if (stack.some((o) => o.el.contains(t))) return;
    if (stack[0].anchor.contains(t)) return; // its button toggles it
    closeMenus(false);
  },
  true,
);
window.addEventListener("blur", () => stack.length && closeMenus(false));
window.addEventListener("resize", () => stack.length && closeMenus(false));
