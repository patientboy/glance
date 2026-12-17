// Connection check (WI-004): what the page says about each stage. No DOM and only erasable
// TypeScript, so `node --experimental-strip-types --test scripts/diagnose.test.mjs` runs it as is.
// Rust decides every result (`src-tauri/src/diag.rs`); this file only words them. The words are
// the UX review's (04-ux-review.md, "Wording"). Server text is never formatted as markup here:
// callers put every string from this module into the page with `textContent`.

export type Outcome = "running" | "passed" | "failed" | "cantCheck" | "notChecked" | "info";

/** Rust's `diag::Code`. `WORDS` below must have an entry for each (typecheck proves it). */
export type Code =
  | "checking"
  | "notChecked"
  | "tookTooLong"
  | "running"
  | "stopped"
  | "needsLogin"
  | "needsApproval"
  | "starting"
  | "noCli"
  | "cliError"
  | "device"
  | "notTailnetTarget"
  | "carried"
  | "notCarried"
  | "unknown"
  | "online"
  | "offline"
  | "keyExpired"
  | "notAPeer"
  | "missing"
  | "direct"
  | "relayed"
  | "open"
  | "unresolved"
  | "refused"
  | "timedOut"
  | "noRoute"
  | "other"
  | "rfb"
  | "notVnc"
  | "closedBeforeHello"
  | "protocol"
  | "offers"
  | "noneSupported"
  | "closed"
  | "remembered"
  | "notRemembered"
  | "cannotProve"
  | "untrusted"
  | "downgrade"
  | "tampered"
  | "notTested"
  | "loginFailed"
  | "slow";

export type AddrClass = "tailscale" | "private" | "public";

export type StageData = {
  port?: number;
  rfb?: { major: number; minor: number };
  types?: number[];
  pinned?: "tls" | "rsa";
  relay?: string;
  addr?: AddrClass;
  io?: string;
  /** The server's own words, cleaned in Rust. Shown with textContent only, never copied. */
  reason?: string;
};

export type StageEvent = { stage: number; result: Outcome; code: Code; earlier?: boolean; data?: StageData };

export type Report = {
  stages: StageEvent[];
  earlier: { kind: string; stage: number | null } | null;
  target: { addr: AddrClass | null; name: string; port: number; usernameSet: boolean };
  export: string;
};

/** Who and where the words are for. */
export type Ctx = {
  /** The machine's label. */
  machine: string;
  host: string;
  port: number;
  mobile: boolean;
  /** "overlay": the session card says Reconnect; anywhere else Connect. */
  surface: "login" | "overlay" | "dialog";
};

export type Words = { evidence: string; next?: string };

/** Rust's `FailKind` names: only these may be sent back as `prior` (Rust refuses anything else). */
export const FAIL_KINDS = [
  "other",
  "unreachable",
  "dropped",
  "closed",
  "loginTimeout",
  "silent",
  "loginFailed",
  "untrusted",
  "unverified",
  "downgrade",
  "refused",
  "tampered",
  "needsLogin",
  "protocol",
  "cancelled",
  "notResumable",
] as const;
export type FailKind = (typeof FAIL_KINDS)[number];

/** A kind Rust sends back, or null for anything else. */
export function priorFor(kind: string | null | undefined): FailKind | null {
  return (FAIL_KINDS as readonly string[]).includes(kind ?? "") ? (kind as FailKind) : null;
}

/**
 * Whether a failure gets an automatic check (FR-1). Not for the person's own Stop or Cancel
 * ("Don't connect" is cancelled), an automatic try Rust refused, or the unverified question.
 */
export function autoCheck(kind: string | null | undefined): boolean {
  const k = priorFor(kind);
  return k !== null && k !== "cancelled" && k !== "notResumable" && k !== "unverified";
}

/** A lost session: "The connection worked, then was lost." (FR-4). */
export function wasConnected(kind: string | null | undefined): boolean {
  return kind === "dropped" || kind === "closed" || kind === "silent";
}

const here = (c: Ctx) => (c.mobile ? "this device" : "this computer");

/** The stage names (UX-7). */
export function stageName(stage: number, c: Ctx): string {
  switch (stage) {
    case 1:
      return `Tailscale on ${here(c)}`;
    case 2:
      return "Connection through Tailscale";
    case 3:
      return `${c.machine} on your tailnet`;
    case 4:
      return "Path";
    case 5:
      return `Port ${c.port}`;
    case 6:
      return "VNC server";
    case 7:
      return "Login methods";
    case 8:
      return "Server identity";
    default:
      return "Login";
  }
}

/** Security types by name; 5 and 129 are both RSA-AES. */
export function typeNames(types: number[] = []): string {
  const name = (t: number) =>
    t === 1 ? "no password" : t === 2 ? "VNC password" : t === 5 || t === 129 ? "RSA-AES" : t === 19 ? "VeNCrypt" : t === 30 ? "Mac login" : `type ${t}`;
  return [...new Set(types.map(name))].join(", ");
}

const PORT_NEXT = (c: Ctx) => `Port ${c.port} isn't a VNC server. Check the port in Machine settings: Screen Sharing and most VNC servers use 5900.`;
const CLOSED_NEXT = "The server may be busy or allow only one viewer. Close other viewers, then check again.";

type Wording = (stage: number, d: StageData, c: Ctx) => Words;

/** Evidence and next step for every code (the next step is used for the first failed row). */
export const WORDS: Record<Code, Wording> = {
  checking: () => ({ evidence: "Checking…" }),
  notChecked: () => ({ evidence: "Not checked" }),
  tookTooLong: () => ({ evidence: "Took too long to check" }),
  running: () => ({ evidence: "Running" }),
  stopped: (_s, _d, c) => ({ evidence: "Turned off", next: `Turn on Tailscale on ${here(c)}, then check again.` }),
  needsLogin: (s, _d, c) =>
    s === 9
      ? { evidence: "The server asked for a login", next: `Enter the username and password for ${c.machine}.` }
      : { evidence: "Logged out", next: `Log in to Tailscale on ${here(c)}, then check again.` },
  needsApproval: (_s, _d, c) => ({
    evidence: "Waiting for approval",
    next: `Ask your tailnet admin to approve ${here(c)} in the Tailscale admin console.`,
  }),
  starting: () => ({ evidence: "Starting", next: "Tailscale is starting. Wait a moment, then check again." }),
  noCli: (s, _d, c) =>
    s === 1
      ? { evidence: `Can't find Tailscale on ${here(c)}`, next: "If Tailscale is installed, make sure it's on and logged in." }
      : { evidence: "Can't check without Tailscale" },
  cliError: (s) => (s === 1 ? { evidence: "Tailscale didn't answer", next: "Make sure Tailscale is on and logged in." } : { evidence: "Tailscale didn't answer" }),
  device: (s) =>
    s === 1
      ? { evidence: "Can't check on this device", next: "Make sure the Tailscale app is on and logged in." }
      : { evidence: "Can't check on this device" },
  notTailnetTarget: (s) => (s === 1 ? { evidence: "Not needed for this address" } : { evidence: "Not a Tailscale address" }),
  carried: () => ({ evidence: "This connection goes through Tailscale" }),
  notCarried: () => ({
    evidence: "This connection isn't going through Tailscale",
    next: "Check the address, or turn off any other VPN, then check again.",
  }),
  unknown: (s) => (s === 4 ? { evidence: "Not known yet (no recent traffic)" } : { evidence: "Can't tell which network was used" }),
  online: () => ({ evidence: "Online" }),
  offline: (_s, _d, c) => ({
    evidence: "Offline",
    next: `${c.machine} is asleep, turned off or logged out of Tailscale. Wake it or turn it on, then check again.`,
  }),
  keyExpired: (_s, _d, c) => ({
    evidence: "Its Tailscale key has expired",
    next: `Log in to Tailscale again on ${c.machine}, or turn off key expiry for it in the Tailscale admin console.`,
  }),
  notAPeer: () => ({ evidence: "Not one of your tailnet's machines" }),
  missing: () => ({ evidence: "Tailscale didn't say" }),
  direct: () => ({ evidence: "Direct" }),
  relayed: (_s, d) => ({ evidence: d.relay ? `Relayed through ${d.relay}: slower than direct` : "Relayed: slower than direct" }),
  open: () => ({ evidence: "Open" }),
  unresolved: (_s, _d, c) => ({
    evidence: `Couldn't find ${c.host}`,
    next: "Check the name. For a MagicDNS name, make sure MagicDNS is on in Tailscale.",
  }),
  refused: (s, _d, c) =>
    s === 7
      ? { evidence: "Refused the connection", next: "Do what the server's message says, or try again later." }
      : {
          evidence: "Nothing is listening",
          next: `Turn on Screen Sharing (Mac) or the VNC server on ${c.machine}, or check the port in Machine settings.`,
        },
  timedOut: (_s, _d, c) => ({
    evidence: "No answer",
    next: `${c.machine} may be asleep, or a firewall or Tailscale access rule blocks port ${c.port}.`,
  }),
  noRoute: (_s, _d, c) => ({ evidence: "No route to it", next: `This computer has no route to ${c.machine}. Check your network or VPN.` }),
  other: (_s, _d, c) => ({ evidence: "Couldn't connect", next: `Check that ${c.machine} is on and the port is right, then check again.` }),
  rfb: (_s, d) => ({ evidence: d.rfb ? `Answered as VNC ${d.rfb.major}.${d.rfb.minor}` : "Answered as VNC" }),
  notVnc: (_s, _d, c) => ({ evidence: "Not a VNC server", next: PORT_NEXT(c) }),
  closedBeforeHello: () => ({ evidence: "Closed the connection straight away", next: CLOSED_NEXT }),
  protocol: (_s, _d, c) => ({
    evidence: "The server sent something Glance didn't expect",
    next: `Restart the VNC server on ${c.machine}, then check again.`,
  }),
  offers: (_s, d) => ({ evidence: `Offers ${typeNames(d.types)}` }),
  noneSupported: (_s, d) => ({
    evidence: `Offers only logins Glance can't use (${typeNames(d.types)})`,
    next: "Turn on a supported login on the server: a VNC password, or encryption (RSA-AES or VeNCrypt).",
  }),
  closed: () => ({ evidence: "Closed the connection before listing its login methods", next: CLOSED_NEXT }),
  // Info, never "passed": the check doesn't re-check the key or certificate (SEC-5, F-4).
  remembered: (_s, d) => ({
    evidence: `A remembered identity (${d.pinned === "tls" ? "certificate" : "RSA key"}); the check doesn't re-check it`,
  }),
  notRemembered: () => ({ evidence: "Not seen before. Glance will ask you to confirm it when you connect." }),
  cannotProve: () => ({ evidence: "This login can't prove the server's identity" }),
  untrusted: (_s, _d, c) => ({
    evidence: "New or changed identity",
    next: c.surface === "overlay" ? "Reconnect to review the new identity." : "Connect to review the new identity.",
  }),
  downgrade: () => ({
    evidence: "Offers only logins that can't prove its identity, though it proved it before",
    next: "Your password wasn't sent. If you changed the server's settings on purpose, use Forget server identity in this machine's settings.",
  }),
  tampered: () => ({
    evidence: "The connection was tampered with or got out of step",
    next: "Someone may be intercepting the connection. Don't retry on this network.",
  }),
  notTested: () => ({ evidence: "Not tested: the check never sends your password" }),
  loginFailed: () => ({
    evidence: "The username or password was wrong",
    next: "Check the username and password. On a Mac, use the account name and password you log in to the Mac with.",
  }),
  slow: () => ({
    evidence: "The login took too long",
    next: "The server was slow to accept the login. Try again; if it keeps happening, restart the VNC server.",
  }),
};

const lowerFirst = (s: string) => s.charAt(0).toLowerCase() + s.slice(1);

/** A stage's words as shown in its row ("When you connected: …" for the original failure). */
export function words(e: StageEvent, c: Ctx): Words {
  const d = e.data ?? {};
  const w = WORDS[e.code]?.(e.stage, d, c) ?? { evidence: "" };
  let next = w.next;
  // FR-6: an address outside the tailnet only works from its own network.
  if (e.stage === 5 && e.result === "failed" && next && (d.addr === "private" || d.addr === "public")) {
    next += " If this is a home-network address, it only works from that network.";
  }
  return { evidence: e.earlier ? `When you connected: ${lowerFirst(w.evidence)}` : w.evidence, next };
}

/** The glyph a row gets: shape and hidden word, never colour alone (UX-3). */
export type Glyph = "running" | "passed" | "failed" | "cantCheck" | "info" | "dash" | "pending";

export function glyphFor(e: StageEvent | undefined): Glyph {
  if (!e) return "pending";
  if (e.result === "notChecked") return "dash";
  return e.result;
}

export function hiddenWord(e: StageEvent | undefined): string {
  if (!e) return "";
  switch (e.result) {
    case "running":
      return "Checking:";
    case "passed":
      return "Passed:";
    case "failed":
      return "Failed:";
    case "cantCheck":
      return "Can't check:";
    case "info":
      return "Info:";
    default:
      return e.code === "notTailnetTarget" ? "Skipped:" : "Not checked:";
  }
}

/** The block's one finding. */
export type Summary = {
  glyph: Glyph | "none";
  title: string;
  step?: string;
  /** A second, muted line (only for a login-only failure). */
  step2?: string;
  /** The server's words for the failed stage (S7 refused), shown as text. */
  server?: string;
  /** Offer "Wake {machine}" (S3 offline). */
  wake: boolean;
  failed?: number;
};

/** 1-based index of the first stage without a final result (for "{step} ({k} of 9)"). */
export function firstOpen(stages: (StageEvent | undefined)[]): number {
  for (let i = 0; i < 9; i++) {
    const s = stages[i];
    if (!s || s.result === "running") return i + 1;
  }
  return 9;
}

/** The finding for a finished run (the States table). */
export function summarize(stages: (StageEvent | undefined)[], c: Ctx): Summary {
  const list = stages.filter((s): s is StageEvent => !!s);
  const failed = list.find((s) => s.result === "failed");
  if (failed) {
    const w = WORDS[failed.code]?.(failed.stage, failed.data ?? {}, c) ?? { evidence: "" };
    const loginOnly = failed.stage === 9;
    return {
      glyph: "failed",
      title: `${stageName(failed.stage, c)}: ${lowerFirst(w.evidence)}`,
      step: words(failed, c).next,
      step2: loginOnly ? "The network, port and server all answered." : undefined,
      server: failed.data?.reason || undefined,
      wake: failed.stage === 3 && failed.code === "offline",
      failed: failed.stage,
    };
  }
  const cant = list.find((s) => s.result === "cantCheck");
  if (cant) {
    return { glyph: "cantCheck", title: "No problem found in the steps Glance could check", step: words(cant, c).next, wake: false };
  }
  const again = c.surface === "overlay" ? "Reconnect" : "Connect";
  return { glyph: "passed", title: "No problem found just now", step: `It may have been brief. ${again} to try again.`, wake: false };
}

/** Said once when a run finishes (UX-5). */
export function announcement(s: Summary, c: Ctx): string {
  if (s.failed) return `Connection check: ${stageName(s.failed, c)} failed. ${s.step ?? ""}`.trim();
  return "Connection check: no problem found.";
}

/** The fallback hint when the clipboard refuses (UX-8). */
export function copyFallback(os: string, mobile: boolean): string {
  if (mobile) return "Couldn't copy. Press and hold the text to copy it.";
  return `Couldn't copy. The text is selected: press ${os === "macos" ? "⌘C" : "Ctrl+C"}.`;
}

/** Only well-formed events are taken from the channel. */
export function isStageEvent(e: unknown): e is StageEvent {
  const s = e as StageEvent | null;
  return (
    typeof s === "object" &&
    s !== null &&
    Number.isInteger(s.stage) &&
    s.stage >= 1 &&
    s.stage <= 9 &&
    typeof s.result === "string" &&
    typeof s.code === "string" &&
    Object.prototype.hasOwnProperty.call(WORDS, s.code)
  );
}
