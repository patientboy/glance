// Settings window: appearance (system / light / dark) and app updates.
//
// Desktop (Windows, macOS) uses Tauri's updater: signed builds published as GitHub Releases,
// described by `latest.json`. Phones can't replace their own app, so they just check the latest
// GitHub release and offer the download.

import { getVersion } from "@tauri-apps/api/app";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";

export type Theme = "system" | "light" | "dark";
export type UpdateMode = "auto" | "ask" | "off";

const REPO = "patientboy/glance";
const RELEASES = `https://github.com/${REPO}/releases`;
const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

// ───────────── Theme ─────────────

const lightQuery = window.matchMedia("(prefers-color-scheme: light)");

export function storedTheme(): Theme {
  const t = localStorage.getItem("glance.theme");
  return t === "light" || t === "dark" ? t : "system";
}

/** Applies a theme to the page and, on desktop, to the native title bar. */
export function applyTheme(theme: Theme, desktop = true) {
  const resolved = theme === "system" ? (lightQuery.matches ? "light" : "dark") : theme;
  document.documentElement.dataset.theme = resolved;
  if (desktop) {
    // null = follow the OS. The title bar then matches, and so does prefers-color-scheme.
    getCurrentWindow()
      .setTheme(theme === "system" ? null : theme)
      .catch(() => {});
  }
}

// Apply as early as possible to avoid a flash of the wrong theme.
applyTheme(storedTheme(), false);

// ───────────── Versions ─────────────

function newer(a: string, b: string) {
  const pa = a.replace(/^v/, "").split(/[.-]/).map((x) => parseInt(x) || 0);
  const pb = b.replace(/^v/, "").split(/[.-]/).map((x) => parseInt(x) || 0);
  for (let i = 0; i < 3; i++) {
    if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) > (pb[i] ?? 0);
  }
  return false;
}

// ───────────── Settings window ─────────────

type Opts = {
  mobile: boolean;
  /** True while connected to a machine: never restart the app then. */
  busy: () => boolean;
  /** Check for updates in the background (only one window should). */
  checks?: boolean;
};

type Found = {
  version: string;
  notesUrl: string;
  /** Desktop: the updater's handle. */
  update?: import("@tauri-apps/plugin-updater").Update;
  downloaded?: boolean;
};

export function initSettings(opts: Opts) {
  const dlg = $<HTMLDialogElement>("settings");
  const status = $("upd-status");
  const checkBtn = $<HTMLButtonElement>("upd-check");
  const banner = $("update-banner");
  const bannerText = $("update-text");
  const bannerGo = $<HTMLButtonElement>("update-go");
  let current = "";
  let found: Found | null = null;
  let busyChecking = false;

  // Theme
  let theme = storedTheme();
  const themeBtns = [...document.querySelectorAll<HTMLButtonElement>("#theme-seg button")];
  const syncTheme = () => themeBtns.forEach((b) => b.classList.toggle("active", b.dataset.theme === theme));
  themeBtns.forEach((b) =>
    b.addEventListener("click", () => {
      theme = b.dataset.theme as Theme;
      localStorage.setItem("glance.theme", theme);
      applyTheme(theme, !opts.mobile);
      syncTheme();
    }),
  );
  lightQuery.addEventListener("change", () => theme === "system" && applyTheme(theme, !opts.mobile));
  applyTheme(theme, !opts.mobile);
  syncTheme();

  // Update mode
  let mode = (localStorage.getItem("glance.updates") as UpdateMode) || (opts.mobile ? "ask" : "auto");
  if (opts.mobile && mode === "auto") mode = "ask";
  const modeBtns = [...document.querySelectorAll<HTMLButtonElement>("#upd-mode button")];
  if (opts.mobile) {
    modeBtns.find((b) => b.dataset.mode === "auto")?.remove();
    $("upd-mode").classList.add("two");
  }
  const syncMode = () => {
    modeBtns.forEach((b) => b.classList.toggle("active", b.dataset.mode === mode));
    $("upd-mode-hint").textContent =
      mode === "auto"
        ? "Updates install when Glance starts. If one arrives while it's open, it downloads in the background and waits for you to choose Restart."
        : mode === "ask"
          ? opts.mobile
            ? "Glance tells you when a new version is out, with a link to download it."
            : "Glance tells you when a new version is out and installs it when you say so."
          : "Glance never checks on its own. Use Check now.";
  };
  modeBtns.forEach((b) =>
    b.addEventListener("click", () => {
      mode = b.dataset.mode as UpdateMode;
      localStorage.setItem("glance.updates", mode);
      syncMode();
    }),
  );
  syncMode();

  const setStatus = (text: string, cls = "") => {
    status.textContent = text;
    status.className = "upd-status " + cls;
  };

  const showBanner = () => {
    if (!found) return banner.classList.add("hidden");
    if (opts.mobile) {
      bannerText.textContent = `Glance ${found.version} is available.`;
      bannerGo.textContent = "Download";
    } else if (found.downloaded) {
      bannerText.textContent = `Glance ${found.version} is ready to install.`;
      bannerGo.textContent = "Restart to update";
    } else {
      bannerText.textContent = `Glance ${found.version} is available.`;
      bannerGo.textContent = "Update now";
    }
    banner.classList.remove("hidden");
  };

  async function lookUp(): Promise<Found | null> {
    if (opts.mobile) {
      const r = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
        headers: { Accept: "application/vnd.github+json" },
      });
      if (r.status === 404) return null; // no releases yet
      if (!r.ok) throw new Error(`GitHub answered ${r.status}`);
      const j = await r.json();
      const v = String(j.tag_name ?? "").replace(/^v/, "");
      return v && newer(v, current) ? { version: v, notesUrl: j.html_url ?? RELEASES } : null;
    }
    const { check } = await import("@tauri-apps/plugin-updater");
    const u = await check({ timeout: 20000 });
    return u ? { version: u.version, notesUrl: `${RELEASES}/tag/v${u.version}`, update: u } : null;
  }

  async function runCheck(manual: boolean) {
    if (busyChecking) return found;
    busyChecking = true;
    checkBtn.disabled = true;
    setStatus("Checking…");
    try {
      const f = await lookUp();
      if (f && found?.version === f.version) {
        // Already known (maybe already downloaded): keep that.
      } else {
        found = f;
      }
      if (!found) setStatus(`You're up to date.`, "ok");
      else setStatus(`Glance ${found.version} is available.`, "new");
      showBanner();
      return found;
    } catch (e) {
      const msg = String(e instanceof Error ? e.message : e);
      setStatus(manual ? `Couldn't check for updates: ${msg}` : "", manual ? "err" : "");
      return null;
    } finally {
      busyChecking = false;
      checkBtn.disabled = false;
    }
  }

  const overlay = $("updating");
  const overlayText = $("updating-text");
  const bar = $("updating-bar");

  async function download(f: Found, visible: boolean) {
    if (!f.update || f.downloaded) return;
    let total = 0;
    let got = 0;
    await f.update.download((ev) => {
      if (ev.event === "Started") total = ev.data.contentLength ?? 0;
      if (ev.event === "Progress") {
        got += ev.data.chunkLength;
        if (visible && total) bar.style.width = `${Math.min(100, (got / total) * 100).toFixed(0)}%`;
      }
    });
    f.downloaded = true;
  }

  /** Download (if needed), install and restart. */
  async function install(f: Found) {
    if (opts.mobile) {
      openUrl(f.notesUrl).catch(() => window.open(f.notesUrl, "_blank"));
      return;
    }
    if (opts.busy()) {
      setStatus("Disconnect first, then update.", "err");
      return;
    }
    dlg.close();
    overlayText.textContent = `Updating Glance to ${f.version}…`;
    bar.style.width = f.downloaded ? "100%" : "0%";
    overlay.classList.remove("hidden");
    try {
      await download(f, true);
      bar.style.width = "100%";
      overlayText.textContent = "Installing…";
      await f.update!.install(); // On Windows the installer takes over and closes Glance.
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } catch (e) {
      overlay.classList.add("hidden");
      setStatus(`Update failed: ${e}`, "err");
      found = f;
      showBanner();
    }
  }

  checkBtn.addEventListener("click", () => runCheck(true));
  bannerGo.addEventListener("click", () => found && install(found));
  $("update-notes").addEventListener("click", () => found && openUrl(found.notesUrl).catch(() => {}));
  $("update-dismiss").addEventListener("click", () => banner.classList.add("hidden"));

  // Open/close
  const open = () => {
    syncTheme();
    syncMode();
    // "This computer" goes with its heading when none of its settings apply (phones, WI-005 UX-5).
    const mine = $("set-this");
    mine.classList.toggle("hidden", [...mine.querySelectorAll(".field")].every((f) => f.classList.contains("hidden")));
    dlg.showModal();
  };
  document.querySelectorAll("[data-settings]").forEach((b) => b.addEventListener("click", open));
  $("settings-close").addEventListener("click", () => dlg.close());
  dlg.addEventListener("click", (e) => e.target === dlg && dlg.close());

  // Automatic checks
  async function background(atLaunch: boolean) {
    if (mode === "off" || opts.checks === false) return;
    const f = await runCheck(false);
    if (!f || opts.mobile || mode !== "auto") return;
    if (atLaunch && !opts.busy()) {
      // Install straight away at startup, before anything is connected.
      await install(f);
    } else {
      try {
        await download(f, false);
        showBanner();
      } catch {
        /* try again next time */
      }
    }
  }

  getVersion()
    .then((v) => {
      current = v;
      $("app-version").textContent = `Glance ${v}`;
    })
    .catch(() => {})
    .finally(() => {
      background(true);
      setInterval(() => background(false), CHECK_EVERY_MS);
    });
}
