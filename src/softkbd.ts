// On-screen keyboard support for phones.
//
// Mobile keyboards don't send reliable key events (Android reports most keys as
// "Unidentified" and composes whole words), so we read what they type from a hidden
// textarea and diff it: deletions become Backspace, insertions become key presses.
// A key bar adds what phone keyboards lack: Esc, Tab, arrows and sticky modifiers.

const XK = {
  BackSpace: 0xff08,
  Tab: 0xff09,
  Return: 0xff0d,
  Escape: 0xff1b,
  Left: 0xff51,
  Up: 0xff52,
  Right: 0xff53,
  Down: 0xff54,
  Shift: 0xffe1,
  Control: 0xffe3,
  Option: 0xffe9,
  Command: 0xffeb,
};

const BAR_KEYS: Record<string, number> = {
  esc: XK.Escape,
  tab: XK.Tab,
  left: XK.Left,
  up: XK.Up,
  down: XK.Down,
  right: XK.Right,
};
const MODS: Record<string, number> = { cmd: XK.Command, opt: XK.Option, ctrl: XK.Control, shift: XK.Shift };

const SENTINEL = "_".repeat(32);

function charKeysym(ch: string): number {
  if (ch === "\n") return XK.Return;
  if (ch === "\t") return XK.Tab;
  const cp = ch.codePointAt(0)!;
  return cp < 0x100 ? cp : 0x01000000 | cp;
}

type Opts = {
  input: HTMLTextAreaElement;
  bar: HTMLElement;
  toggle: HTMLElement;
  sendKey: (down: boolean, keysym: number) => void;
  active: () => boolean;
};

export function initSoftKeyboard(o: Opts) {
  const sticky = new Set<string>();
  let last = SENTINEL;
  let composing = false;

  function tap(ks: number) {
    const mods = [...sticky].map((m) => MODS[m]);
    for (const m of mods) o.sendKey(true, m);
    o.sendKey(true, ks);
    o.sendKey(false, ks);
    for (const m of mods.reverse()) o.sendKey(false, m);
    if (sticky.size) {
      sticky.clear();
      syncBar();
    }
  }

  function reset() {
    o.input.value = SENTINEL;
    last = SENTINEL;
    o.input.setSelectionRange(SENTINEL.length, SENTINEL.length);
  }

  function syncBar() {
    for (const b of o.bar.querySelectorAll<HTMLButtonElement>("[data-mod]")) {
      const on = sticky.has(b.dataset.mod!);
      b.classList.toggle("on", on);
      b.setAttribute("aria-pressed", String(on));
    }
  }

  o.input.addEventListener("input", () => {
    if (!o.active()) return;
    const v = o.input.value;
    let p = 0;
    while (p < last.length && p < v.length && last[p] === v[p]) p++;
    for (let i = 0; i < last.length - p; i++) tap(XK.BackSpace);
    for (const ch of v.slice(p)) tap(charKeysym(ch));
    last = v;
    if (!composing && (v.length < 8 || v.length > 96)) reset();
  });
  o.input.addEventListener("compositionstart", () => (composing = true));
  o.input.addEventListener("compositionend", () => {
    composing = false;
    // Let the final input event land before resetting.
    setTimeout(() => {
      if (!composing) reset();
    }, 0);
  });
  // Keys the diff can't see (arrows, Esc on hardware/tablet keyboards).
  o.input.addEventListener("keydown", (e) => {
    const named: Record<string, number> = {
      Escape: XK.Escape,
      ArrowLeft: XK.Left,
      ArrowRight: XK.Right,
      ArrowUp: XK.Up,
      ArrowDown: XK.Down,
      Tab: XK.Tab,
    };
    const ks = named[e.key];
    if (ks !== undefined) {
      e.preventDefault();
      tap(ks);
    }
  });

  o.input.addEventListener("focus", () => {
    reset();
    o.bar.classList.add("show");
    o.toggle.classList.add("on");
    o.toggle.setAttribute("aria-pressed", "true");
  });
  o.input.addEventListener("blur", () => {
    o.bar.classList.remove("show");
    o.toggle.classList.remove("on");
    o.toggle.setAttribute("aria-pressed", "false");
  });

  // Keep the bar above the keyboard on iOS, where fixed elements don't move with it.
  const vv = window.visualViewport;
  if (vv) {
    const place = () => {
      const covered = window.innerHeight - (vv.height + vv.offsetTop);
      o.bar.style.bottom = `${Math.max(0, covered)}px`;
    };
    vv.addEventListener("resize", place);
    vv.addEventListener("scroll", place);
  }

  // Bar buttons must not steal focus from the textarea (that would close the keyboard).
  o.bar.addEventListener("pointerdown", (e) => e.preventDefault());
  o.bar.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button");
    if (!b) return;
    if (b.dataset.mod) {
      const m = b.dataset.mod;
      if (sticky.has(m)) sticky.delete(m);
      else sticky.add(m);
      syncBar();
    } else if (b.dataset.key && BAR_KEYS[b.dataset.key] !== undefined) {
      tap(BAR_KEYS[b.dataset.key]);
    } else if (b.dataset.action === "hide") {
      o.input.blur();
    }
  });

  o.toggle.addEventListener("pointerdown", (e) => e.preventDefault());
  o.toggle.addEventListener("click", () => {
    if (document.activeElement === o.input) o.input.blur();
    else o.input.focus();
  });

  return {
    /** True when this keydown belongs to the on-screen keyboard (the diff handles it). */
    owns(e: KeyboardEvent) {
      return e.target === o.input;
    },
    hide() {
      o.input.blur();
    },
  };
}
