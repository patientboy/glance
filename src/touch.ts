// Trackpad-style touch control for phones and tablets.
//
//   1 finger drag     → move the pointer (relative, like a laptop trackpad)
//   1 finger tap      → left click
//   tap, then hold    → drag (left button held)
//   2 finger tap      → right click
//   2 finger drag     → scroll
//   pinch             → zoom the view (the pointer stays where it is)

type Opts = {
  canvas: HTMLCanvasElement;
  stage: HTMLElement;
  cursorEl: HTMLElement;
  fbSize: () => { w: number; h: number };
  active: () => boolean;
  getPos: () => { x: number; y: number };
  setPos: (x: number, y: number) => void;
  sendPointer: (mask: number, x: number, y: number) => void;
  cursorImage: () => { url: string; w: number; h: number; hx: number; hy: number } | null;
};

type Pt = { x: number; y: number };

const TAP_MS = 250;
const TAP_SLOP = 10;
const DRAG_WINDOW_MS = 300;
const SPEED = 1.6;
const SCROLL_STEP = 24;

export function initTouch(o: Opts) {
  const touches = new Map<number, Pt>();
  let start: { t: number; pts: Map<number, Pt>; maxFingers: number; moved: boolean } | null = null;
  let lastTapEnd = 0;
  let dragging = false;
  let gesture: "none" | "scroll" | "pinch" = "none";
  let pinch0 = { d: 0, zoom: 1, mid: { x: 0, y: 0 }, c: { x: 0, y: 0 } };
  let scrollAcc = 0;
  let zoom = 1;
  let tx = 0;
  let ty = 0;

  const isTouch = (e: PointerEvent) => e.pointerType === "touch";

  function applyTransform() {
    if (zoom <= 1.001) {
      zoom = 1;
      tx = ty = 0;
    }
    o.canvas.style.transformOrigin = "0 0";
    o.canvas.style.transform = zoom === 1 ? "" : `translate(${tx}px, ${ty}px) scale(${zoom})`;
    placeCursor();
  }

  /** Screen position of an fb pixel. */
  function toScreen(p: Pt): Pt {
    const r = o.canvas.getBoundingClientRect();
    const { w, h } = o.fbSize();
    return { x: r.left + (p.x * r.width) / w, y: r.top + (p.y * r.height) / h };
  }

  function placeCursor() {
    if (!o.active() || !o.fbSize().w) return;
    const r = o.canvas.getBoundingClientRect();
    const scale = r.width / o.fbSize().w;
    const s = toScreen(o.getPos());
    const img = o.cursorImage();
    const el = o.cursorEl;
    if (img) {
      el.style.backgroundImage = `url(${img.url})`;
      el.style.width = `${img.w * scale}px`;
      el.style.height = `${img.h * scale}px`;
      el.style.left = `${s.x - img.hx * scale}px`;
      el.style.top = `${s.y - img.hy * scale}px`;
      el.classList.remove("default");
    } else {
      el.style.backgroundImage = "";
      el.style.width = el.style.height = "";
      el.style.left = `${s.x}px`;
      el.style.top = `${s.y}px`;
      el.classList.add("default");
    }
  }

  /** When zoomed in, pan so the pointer stays on screen. */
  function follow() {
    if (zoom === 1) return;
    const s = toScreen(o.getPos());
    const m = 40;
    const vw = o.stage.clientWidth;
    const vh = o.stage.clientHeight;
    if (s.x < m) tx += m - s.x;
    if (s.x > vw - m) tx -= s.x - (vw - m);
    if (s.y < m) ty += m - s.y;
    if (s.y > vh - m) ty -= s.y - (vh - m);
    applyTransform();
  }

  function moveBy(dx: number, dy: number) {
    const r = o.canvas.getBoundingClientRect();
    const { w, h } = o.fbSize();
    const k = (SPEED * w) / r.width;
    const p = o.getPos();
    const x = Math.max(0, Math.min(w - 1, p.x + dx * k));
    const y = Math.max(0, Math.min(h - 1, p.y + dy * k));
    o.setPos(x, y);
    o.sendPointer(dragging ? 1 : 0, Math.round(x), Math.round(y));
    follow();
    placeCursor();
  }

  function click(mask: number) {
    const p = o.getPos();
    const x = Math.round(p.x);
    const y = Math.round(p.y);
    o.sendPointer(mask, x, y);
    o.sendPointer(0, x, y);
  }

  const dist = (a: Pt, b: Pt) => Math.hypot(a.x - b.x, a.y - b.y);
  const mid = (a: Pt, b: Pt) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
  const two = () => [...touches.values()].slice(0, 2) as [Pt, Pt];

  o.canvas.addEventListener("pointerdown", (e) => {
    if (!isTouch(e) || !o.active()) return;
    e.preventDefault();
    try {
      o.canvas.setPointerCapture(e.pointerId);
    } catch {
      /* capture is best-effort */
    }
    touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (touches.size === 1) {
      start = { t: performance.now(), pts: new Map(touches), maxFingers: 1, moved: false };
      gesture = "none";
      // Second touch shortly after a tap → press and hold the left button (drag).
      if (performance.now() - lastTapEnd < DRAG_WINDOW_MS) {
        dragging = true;
        const p = o.getPos();
        o.sendPointer(1, Math.round(p.x), Math.round(p.y));
      }
    } else if (start) {
      start.maxFingers = Math.max(start.maxFingers, touches.size);
      const [a, b] = two();
      const r = o.canvas.getBoundingClientRect();
      const m = mid(a, b);
      pinch0 = {
        d: dist(a, b),
        zoom,
        mid: m,
        // canvas-local (unscaled CSS px) point under the fingers
        c: { x: (m.x - r.left) / zoom, y: (m.y - r.top) / zoom },
      };
      scrollAcc = 0;
    }
  });

  o.canvas.addEventListener("pointermove", (e) => {
    if (!isTouch(e) || !touches.has(e.pointerId) || !o.active()) return;
    e.preventDefault();
    const prev = touches.get(e.pointerId)!;
    const cur = { x: e.clientX, y: e.clientY };
    touches.set(e.pointerId, cur);
    if (start && !start.moved) {
      const s0 = start.pts.get(e.pointerId);
      if (s0 && dist(s0, cur) > TAP_SLOP) start.moved = true;
    }

    if (touches.size === 1) {
      if (start?.maxFingers === 1) moveBy(cur.x - prev.x, cur.y - prev.y);
      return;
    }

    const [a, b] = two();
    const d = dist(a, b);
    const m = mid(a, b);
    if (gesture === "none" && start?.moved) {
      gesture = Math.abs(d - pinch0.d) > 24 ? "pinch" : "scroll";
    }
    if (gesture === "pinch") {
      zoom = Math.max(1, Math.min(5, (pinch0.zoom * d) / pinch0.d));
      // Keep the canvas point that started under the fingers under them.
      const r = o.canvas.getBoundingClientRect();
      const layoutLeft = r.left - tx;
      const layoutTop = r.top - ty;
      tx = m.x - layoutLeft - zoom * pinch0.c.x;
      ty = m.y - layoutTop - zoom * pinch0.c.y;
      applyTransform();
    } else if (gesture === "scroll" && e.pointerId === [...touches.keys()][0]) {
      scrollAcc += cur.y - prev.y;
      while (Math.abs(scrollAcc) >= SCROLL_STEP) {
        // Finger up → reveal content further down (like a phone).
        click(scrollAcc < 0 ? 16 : 8);
        scrollAcc -= Math.sign(scrollAcc) * SCROLL_STEP;
      }
    }
  });

  function end(e: PointerEvent) {
    if (!isTouch(e) || !touches.has(e.pointerId)) return;
    e.preventDefault();
    touches.delete(e.pointerId);
    if (touches.size > 0 || !start) return;

    const quick = performance.now() - start.t < TAP_MS && !start.moved;
    if (dragging) {
      dragging = false;
      const p = o.getPos();
      o.sendPointer(0, Math.round(p.x), Math.round(p.y));
      if (quick) {
        // A double tap: the press above already counted as the second click's down.
        lastTapEnd = 0;
      }
    } else if (quick && start.maxFingers === 1) {
      click(1);
      lastTapEnd = performance.now();
    } else if (quick && start.maxFingers === 2) {
      click(4);
    }
    start = null;
    gesture = "none";
  }
  o.canvas.addEventListener("pointerup", end);
  o.canvas.addEventListener("pointercancel", end);

  return {
    reset() {
      zoom = 1;
      applyTransform();
    },
    placeCursor,
  };
}
