import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

type Direction = "up" | "down" | "left" | "right";

const FOCUSABLE_SELECTOR = [
  "button:not(:disabled)",
  "a[href]",
  "input:not(:disabled)",
  "select:not(:disabled)",
  "textarea:not(:disabled)",
  '[tabindex="0"]',
].join(", ");

const STICK_DEADZONE = 0.55;
const REPEAT_INITIAL_MS = 320;
const REPEAT_INTERVAL_MS = 105;
const NAV_SOUND_COOLDOWN_MS = 45;

let lastNavSoundAt = 0;

/**
 * Plays a soft, warm console-style tick natively via Rust (Win32 PlaySoundW).
 * Works immediately with zero WebView2 autoplay restrictions or external audio files.
 */
function playLibraryNavTick() {
  const nowMs = performance.now();
  if (nowMs - lastNavSoundAt < NAV_SOUND_COOLDOWN_MS) return;
  lastNavSoundAt = nowMs;
  void invoke("play_nav_sound").catch(() => {});
}

function isVisible(el: HTMLElement): boolean {
  if (el.getAttribute("aria-hidden") === "true") return false;
  const style = window.getComputedStyle(el);
  if (style.display === "none" || style.visibility === "hidden") return false;
  const rect = el.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0;
}

function getModalFocusable(modal: HTMLElement): HTMLElement[] {
  return Array.from(modal.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(isVisible);
}

function getGameCards(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>(".games-grid .game-card")).filter(
    isVisible
  );
}

/**
 * Groups visible `.game-card` elements into exact visual rows based on their top coordinate.
 * Guarantees Left/Right/Up/Down never drift sideways or jump onto hidden card sub-buttons.
 */
function getCardGrid(): HTMLElement[][] {
  const cards = getGameCards();
  const rows: { top: number; items: HTMLElement[] }[] = [];

  for (const card of cards) {
    const r = card.getBoundingClientRect();
    let row = rows.find((existing) => Math.abs(existing.top - r.top) < 20);
    if (!row) {
      row = { top: r.top, items: [] };
      rows.push(row);
    }
    row.items.push(card);
  }

  rows.sort((a, b) => a.top - b.top);
  for (const row of rows) {
    row.items.sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left);
  }
  return rows.map((r) => r.items);
}

function getChips(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>(".chip-row .chip")).filter(isVisible);
}

function getTopbarItems(): HTMLElement[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>(
      ".topbar input:not(:disabled), .topbar select:not(:disabled), .topbar button:not(:disabled)"
    )
  ).filter(isVisible);
}

function getSidebarItems(): HTMLElement[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>(
      ".sidebar .nav-item:not(:disabled), .sidebar .now-playing-stop:not(:disabled), .sidebar .sidebar-footer button:not(:disabled)"
    )
  ).filter(isVisible);
}

function nearestByX(target: HTMLElement, list: HTMLElement[]): HTMLElement | null {
  if (list.length === 0) return null;
  const tr = target.getBoundingClientRect();
  const tx = tr.left + tr.width / 2;
  let best = list[0];
  let bestDist = Infinity;
  for (const el of list) {
    const r = el.getBoundingClientRect();
    const cx = r.left + r.width / 2;
    const d = Math.abs(cx - tx);
    if (d < bestDist) {
      bestDist = d;
      best = el;
    }
  }
  return best;
}

function findNextInModal(
  current: HTMLElement,
  candidates: HTMLElement[],
  dir: Direction
): HTMLElement | null {
  const cur = current.getBoundingClientRect();
  const cx = cur.left + cur.width / 2;
  const cy = cur.top + cur.height / 2;

  let best: HTMLElement | null = null;
  let bestScore = Infinity;

  for (const el of candidates) {
    if (el === current || current.contains(el) || el.contains(current)) continue;
    const r = el.getBoundingClientRect();
    const tx = r.left + r.width / 2;
    const ty = r.top + r.height / 2;
    const dx = tx - cx;
    const dy = ty - cy;

    let primary = 0;
    let secondary = 0;
    let overlaps = false;

    if (dir === "right") {
      if (dx <= 6) continue;
      primary = dx;
      secondary = Math.abs(dy);
      overlaps = r.bottom > cur.top + 4 && r.top < cur.bottom - 4;
    } else if (dir === "left") {
      if (dx >= -6) continue;
      primary = -dx;
      secondary = Math.abs(dy);
      overlaps = r.bottom > cur.top + 4 && r.top < cur.bottom - 4;
    } else if (dir === "down") {
      if (dy <= 6) continue;
      primary = dy;
      secondary = Math.abs(dx);
      overlaps = r.right > cur.left + 4 && r.left < cur.right - 4;
    } else {
      if (dy >= -6) continue;
      primary = -dy;
      secondary = Math.abs(dx);
      overlaps = r.right > cur.left + 4 && r.left < cur.right - 4;
    }

    const weight = overlaps ? 0.45 : 2.3;
    const score = primary + secondary * weight;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }

  return best;
}

function focusElement(el: HTMLElement | null, withCardSound = false) {
  if (!el) return;
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  if (withCardSound && el.classList.contains("game-card") && !document.querySelector(".modal-panel")) {
    playLibraryNavTick();
  }
}

function focusPreferredTarget() {
  const modal = document.querySelector<HTMLElement>(".modal-panel");
  if (modal) {
    const items = getModalFocusable(modal);
    const first = items.find((el) => !el.classList.contains("modal-close"));
    focusElement(first ?? items[0] ?? null);
    return;
  }

  // Prefer the Now Playing Stop button so returning from a game lets you press A to stop immediately
  const runningStop = document.querySelector<HTMLElement>(".now-playing-stop");
  if (runningStop) {
    focusElement(runningStop);
    return;
  }

  const firstCard = getGameCards()[0];
  if (firstCard) {
    focusElement(firstCard);
    return;
  }

  const activeNav = document.querySelector<HTMLElement>(".nav-item.active");
  focusElement(activeNav);
}

function readDirection(gp: Gamepad): Direction | null {
  const b = gp.buttons;
  if (b[12]?.pressed) return "up";
  if (b[13]?.pressed) return "down";
  if (b[14]?.pressed) return "left";
  if (b[15]?.pressed) return "right";

  const lx = gp.axes[0] ?? 0;
  const ly = gp.axes[1] ?? 0;
  if (Math.abs(lx) > Math.abs(ly)) {
    if (lx < -STICK_DEADZONE) return "left";
    if (lx > STICK_DEADZONE) return "right";
  } else {
    if (ly < -STICK_DEADZONE) return "up";
    if (ly > STICK_DEADZONE) return "down";
  }
  return null;
}

function cycleButtons(selector: string, delta: number) {
  const buttons = Array.from(document.querySelectorAll<HTMLElement>(selector)).filter(isVisible);
  if (buttons.length === 0) return;
  const activeIdx = buttons.findIndex(
    (el) => el.classList.contains("active") || el.getAttribute("aria-selected") === "true"
  );
  const start = activeIdx >= 0 ? activeIdx : 0;
  const nextIdx = (start + delta + buttons.length) % buttons.length;
  buttons[nextIdx].click();
}

export function useGamepadNav(
  enabled: boolean,
  onOpenSettings: () => void,
  onSummon?: () => void
) {
  const [isGamepadActive, setIsGamepadActive] = useState(false);

  useEffect(() => {
    document.documentElement.dataset.gamepad = isGamepadActive ? "on" : "off";
  }, [isGamepadActive]);

  useEffect(() => {
    if (!enabled) {
      setIsGamepadActive(false);
      return;
    }

    let rafId: number | null = null;
    let prevButtons: boolean[] = [];
    let ignoreHeldUntilRelease = false;
    let summonCooldownUntil = 0;
    let lastDir: Direction | null = null;
    let nextRepeatAt = 0;
    let lastFocusedCard: HTMLElement | null = null;

    const getConnectedGamepad = (): Gamepad | null => {
      if (typeof navigator.getGamepads !== "function") return null;
      const pads = navigator.getGamepads();
      for (const pad of pads) {
        if (pad && pad.connected) return pad;
      }
      return null;
    };

    const snapshotButtons = (pad: Gamepad | null) => {
      prevButtons = pad ? pad.buttons.map((b) => b.pressed) : [];
    };

    const stopLoop = () => {
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
    };

    const handleAction = (btnIndex: number) => {
      setIsGamepadActive(true);
      const rawActive = document.activeElement as HTMLElement | null;
      // Never get stuck on internal card sub-buttons
      const active = rawActive?.closest<HTMLElement>(".game-card") ?? rawActive;
      const modal = document.querySelector<HTMLElement>(".modal-panel");

      // A (Cross): confirm / open focused element
      if (btnIndex === 0) {
        if (!active || active === document.body || (modal && !modal.contains(active))) {
          focusPreferredTarget();
          return;
        }
        const tag = active.tagName;
        if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") {
          active.focus();
          return;
        }
        active.click();
        return;
      }

      // B (Circle): close modal, blur input, or return focus to sidebar
      if (btnIndex === 1) {
        const modalClose = document.querySelector<HTMLElement>(".modal-close");
        if (modalClose) {
          modalClose.click();
          setTimeout(() => focusPreferredTarget(), 60);
          return;
        }
        if (
          active &&
          (active.tagName === "INPUT" ||
            active.tagName === "TEXTAREA" ||
            active.tagName === "SELECT")
        ) {
          active.blur();
          focusPreferredTarget();
          return;
        }
        const activeNav = document.querySelector<HTMLElement>(".nav-item.active");
        focusElement(activeNav);
        return;
      }

      // X (Square): quick Play / Stop on focused game card or Now Playing card
      if (btnIndex === 2) {
        if (active?.classList.contains("game-card")) {
          active.querySelector<HTMLElement>(".card-play-pill")?.click();
          return;
        }
        const nowCard = active?.closest<HTMLElement>(".now-playing-card");
        if (nowCard) {
          nowCard.querySelector<HTMLElement>(".now-playing-stop")?.click();
          return;
        }
        const anyStop = document.querySelector<HTMLElement>(".now-playing-stop");
        if (anyStop && !modal) {
          focusElement(anyStop);
          return;
        }
        return;
      }

      // Y (Triangle): toggle Favorite on focused game card
      if (btnIndex === 3) {
        if (active?.classList.contains("game-card")) {
          active.querySelector<HTMLElement>(".fav-btn")?.click();
        }
        return;
      }

      // LB / RB (L1 / R1): cycle modal tabs or sidebar collections
      if (btnIndex === 4 || btnIndex === 5) {
        const delta = btnIndex === 4 ? -1 : 1;
        if (document.querySelector(".modal-panel .tab-btn")) {
          cycleButtons(".modal-panel .tab-btn", delta);
        } else if (!modal) {
          cycleButtons(".sidebar .nav-item", delta);
        }
        return;
      }

      // Start / Menu: open Settings when no modal is open
      if (btnIndex === 9 && !modal) {
        onOpenSettings();
        setTimeout(() => focusPreferredTarget(), 80);
      }
    };

    const moveFocus = (dir: Direction) => {
      setIsGamepadActive(true);
      const modal = document.querySelector<HTMLElement>(".modal-panel");

      // Inside a modal: strict 2D spatial navigation within the modal
      if (modal) {
        const candidates = getModalFocusable(modal);
        if (candidates.length === 0) return;
        const active = document.activeElement as HTMLElement | null;
        if (!active || !modal.contains(active)) {
          focusPreferredTarget();
          return;
        }
        const next = findNextInModal(active, candidates, dir);
        if (next) focusElement(next);
        return;
      }

      const rawActive = document.activeElement as HTMLElement | null;
      // Snap back to the card itself if focus ever landed inside a card sub-button
      const active = rawActive?.closest<HTMLElement>(".game-card") ?? rawActive;

      if (!active || active === document.body) {
        focusPreferredTarget();
        const focused = document.activeElement as HTMLElement | null;
        if (focused?.classList.contains("game-card")) {
          lastFocusedCard = focused;
          playLibraryNavTick();
        }
        return;
      }

      // Zone 1: Library game card grid (exact row/column movement!)
      if (active.classList.contains("game-card")) {
        const grid = getCardGrid();
        let rowIdx = -1;
        let colIdx = -1;
        for (let r = 0; r < grid.length; r++) {
          const c = grid[r].indexOf(active);
          if (c !== -1) {
            rowIdx = r;
            colIdx = c;
            break;
          }
        }
        if (rowIdx === -1) {
          focusPreferredTarget();
          return;
        }

        if (dir === "left") {
          if (colIdx > 0) {
            const target = grid[rowIdx][colIdx - 1];
            lastFocusedCard = target;
            focusElement(target, true);
          } else {
            // Left edge of grid -> enter sidebar (Now Playing Stop if running, else active collection)
            const stopBtn = document.querySelector<HTMLElement>(".now-playing-stop");
            const activeNav = document.querySelector<HTMLElement>(".nav-item.active");
            focusElement(stopBtn ?? activeNav);
          }
          return;
        }

        if (dir === "right") {
          if (colIdx < grid[rowIdx].length - 1) {
            const target = grid[rowIdx][colIdx + 1];
            lastFocusedCard = target;
            focusElement(target, true);
          }
          // Right edge of row -> stay put cleanly (never jump to chips!)
          return;
        }

        if (dir === "down") {
          if (rowIdx < grid.length - 1) {
            const nextRow = grid[rowIdx + 1];
            const target = nextRow[Math.min(colIdx, nextRow.length - 1)];
            lastFocusedCard = target;
            focusElement(target, true);
          }
          return;
        }

        if (dir === "up") {
          if (rowIdx > 0) {
            const prevRow = grid[rowIdx - 1];
            const target = prevRow[Math.min(colIdx, prevRow.length - 1)];
            lastFocusedCard = target;
            focusElement(target, true);
          } else {
            // Top row of grid -> jump to platform chips or topbar
            const chips = getChips();
            if (chips.length > 0) {
              focusElement(nearestByX(active, chips));
            } else {
              focusElement(nearestByX(active, getTopbarItems()));
            }
          }
          return;
        }
      }

      // Zone 2: Platform filter chips
      if (active.classList.contains("chip")) {
        const chips = getChips();
        const idx = chips.indexOf(active);
        if (dir === "left") {
          if (idx > 0) {
            focusElement(chips[idx - 1]);
          } else {
            focusElement(document.querySelector<HTMLElement>(".nav-item.active"));
          }
        } else if (dir === "right") {
          if (idx >= 0 && idx < chips.length - 1) {
            focusElement(chips[idx + 1]);
          }
        } else if (dir === "down") {
          const firstRow = getCardGrid()[0] ?? [];
          const target = nearestByX(active, firstRow);
          if (target) {
            lastFocusedCard = target;
            focusElement(target, true);
          }
        } else if (dir === "up") {
          focusElement(nearestByX(active, getTopbarItems()));
        }
        return;
      }

      // Zone 3: Sidebar (collections, Now playing Stop, footer buttons)
      if (active.closest(".sidebar")) {
        const items = getSidebarItems();
        const idx = items.indexOf(active);
        if (dir === "up" && idx > 0) {
          focusElement(items[idx - 1]);
        } else if (dir === "down" && idx >= 0 && idx < items.length - 1) {
          focusElement(items[idx + 1]);
        } else if (dir === "right") {
          const cards = getGameCards();
          const target =
            lastFocusedCard && cards.includes(lastFocusedCard)
              ? lastFocusedCard
              : cards[0] ?? null;
          if (target) {
            lastFocusedCard = target;
            focusElement(target, true);
          } else {
            const topItems = getTopbarItems();
            focusElement(topItems[0] ?? null);
          }
        }
        return;
      }

      // Zone 4: Topbar (search, sort, card size)
      if (active.closest(".topbar")) {
        const items = getTopbarItems();
        const idx = items.indexOf(active);
        if (dir === "left") {
          if (idx > 0) {
            focusElement(items[idx - 1]);
          } else {
            focusElement(document.querySelector<HTMLElement>(".nav-item.active"));
          }
        } else if (dir === "right") {
          if (idx >= 0 && idx < items.length - 1) {
            focusElement(items[idx + 1]);
          }
        } else if (dir === "down") {
          const chips = getChips();
          if (chips.length > 0) {
            focusElement(nearestByX(active, chips));
          } else {
            const firstRow = getCardGrid()[0] ?? [];
            const target = nearestByX(active, firstRow);
            if (target) {
              lastFocusedCard = target;
              focusElement(target, true);
            }
          }
        }
        return;
      }

      // Fallback for any other element (e.g. empty-state buttons)
      focusPreferredTarget();
    };

    const tick = (now: number) => {
      rafId = null;
      if (!document.hasFocus()) {
        return;
      }

      const pad = getConnectedGamepad();
      if (!pad) {
        return;
      }

      if (ignoreHeldUntilRelease || now < summonCooldownUntil) {
        const anyDown = pad.buttons.some((b) => b.pressed);
        snapshotButtons(pad);
        if (!anyDown && now >= summonCooldownUntil) {
          ignoreHeldUntilRelease = false;
        }
        rafId = requestAnimationFrame(tick);
        return;
      }

      // Suppress single-button UI actions (like RB cycling Ready -> Favorites) while
      // Select/Back/Minus (8) or Home/Guide (16) is held as part of the summon shortcut
      const summonModifierHeld = Boolean(
        pad.buttons[8]?.pressed || pad.buttons[16]?.pressed
      );
      if (summonModifierHeld) {
        snapshotButtons(pad);
        rafId = requestAnimationFrame(tick);
        return;
      }

      // Handle fresh button presses
      for (const idx of [0, 1, 2, 3, 4, 5, 9]) {
        const pressed = Boolean(pad.buttons[idx]?.pressed);
        const wasPressed = Boolean(prevButtons[idx]);
        if (pressed && !wasPressed) {
          handleAction(idx);
        }
      }
      snapshotButtons(pad);

      // Handle D-Pad / Left Stick directional navigation with repeat
      const dir = readDirection(pad);
      if (dir) {
        if (dir !== lastDir) {
          moveFocus(dir);
          lastDir = dir;
          nextRepeatAt = now + REPEAT_INITIAL_MS;
        } else if (now >= nextRepeatAt) {
          moveFocus(dir);
          nextRepeatAt = now + REPEAT_INTERVAL_MS;
        }
      } else {
        lastDir = null;
      }

      rafId = requestAnimationFrame(tick);
    };

    const startLoop = (ignoreCurrentlyHeld = false) => {
      if (!document.hasFocus()) return;
      const pad = getConnectedGamepad();
      if (!pad) return;
      if (ignoreCurrentlyHeld) {
        ignoreHeldUntilRelease = true;
        snapshotButtons(pad);
      }
      if (rafId === null) {
        rafId = requestAnimationFrame(tick);
      }
    };

    const onFocus = () => startLoop(true);
    const onBlur = () => {
      stopLoop();
      lastDir = null;
    };
    const onGamepadConnected = () => startLoop(true);
    const onGamepadDisconnected = () => {
      if (!getConnectedGamepad()) {
        stopLoop();
        setIsGamepadActive(false);
      }
    };
    const onMouseMove = () => {
      setIsGamepadActive((prev) => (prev ? false : prev));
    };

    window.addEventListener("focus", onFocus);
    window.addEventListener("blur", onBlur);
    window.addEventListener("gamepadconnected", onGamepadConnected);
    window.addEventListener("gamepaddisconnected", onGamepadDisconnected);
    window.addEventListener("mousemove", onMouseMove, { passive: true });

    let unlistenSummon: (() => void) | undefined;
    listen("gamepad-summon", () => {
      setIsGamepadActive(true);
      ignoreHeldUntilRelease = true;
      summonCooldownUntil = performance.now() + 550;
      snapshotButtons(getConnectedGamepad());
      onSummon?.();
      setTimeout(() => {
        focusPreferredTarget();
        startLoop(true);
      }, 110);
    }).then((fn) => {
      unlistenSummon = fn;
    });

    startLoop(true);

    return () => {
      stopLoop();
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("gamepadconnected", onGamepadConnected);
      window.removeEventListener("gamepaddisconnected", onGamepadDisconnected);
      window.removeEventListener("mousemove", onMouseMove);
      if (unlistenSummon) unlistenSummon();
    };
  }, [enabled, onOpenSettings, onSummon]);

  return { isGamepadActive };
}
