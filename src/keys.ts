// Browser KeyboardEvent → X11 keysym (what RFB KeyEvent carries).

const XK_CONTROL_L = 0xffe3;
const XK_SUPER_L = 0xffeb; // macOS Screen Sharing maps Super to ⌘ Command

const BY_CODE: Record<string, number> = {
  Backspace: 0xff08,
  Tab: 0xff09,
  Enter: 0xff0d,
  NumpadEnter: 0xff0d,
  Escape: 0xff1b,
  Delete: 0xffff,
  Home: 0xff50,
  ArrowLeft: 0xff51,
  ArrowUp: 0xff52,
  ArrowRight: 0xff53,
  ArrowDown: 0xff54,
  PageUp: 0xff55,
  PageDown: 0xff56,
  End: 0xff57,
  Insert: 0xff63,
  ContextMenu: 0xff67,
  ShiftLeft: 0xffe1,
  ShiftRight: 0xffe2,
  ControlLeft: XK_CONTROL_L,
  ControlRight: 0xffe4,
  CapsLock: 0xffe5,
  AltLeft: 0xffe9, // ⌥ Option
  AltRight: 0xffea,
  MetaLeft: XK_SUPER_L,
  MetaRight: 0xffec,
};
for (let i = 1; i <= 19; i++) BY_CODE[`F${i}`] = 0xffbe + i - 1;

/**
 * @param ctrlIsCmd Windows-friendly layout: left Ctrl sends ⌘ so Ctrl+C/V/Z/Tab work
 *                  like on Windows, and the Windows key sends Control.
 */
export function keysymFor(e: KeyboardEvent, ctrlIsCmd: boolean): number | null {
  if (ctrlIsCmd) {
    if (e.code === "ControlLeft") return XK_SUPER_L;
    if (e.code === "MetaLeft" || e.code === "MetaRight") return XK_CONTROL_L;
  }
  const byCode = BY_CODE[e.code];
  if (byCode !== undefined) return byCode;

  const k = e.key;
  if ([...k].length === 1) {
    const cp = k.codePointAt(0)!;
    if ((cp >= 0x20 && cp < 0x7f) || (cp >= 0xa0 && cp <= 0xff)) return cp;
    if (cp >= 0x100) return 0x01000000 | cp; // Unicode keysym
  }
  return null;
}
