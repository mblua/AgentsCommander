import { Accessor, createEffect, createMemo, createSignal, on, onCleanup } from "solid-js";
import type {
  AcWorkgroup,
  AcAgentReplica,
  SessionRepo,
  TelegramBotConfig,
} from "../../../../shared/types";
import { workgroupGroupsStore } from "../../../stores/workgroup-groups";
import { CONTEXT_MENU_VIEWPORT_MARGIN, CONTEXT_MENU_CLOSE_GRACE_MS } from "../rows/Identity";
type ReplicaMenuTarget = {
  wg: AcWorkgroup;
  replica: AcAgentReplica;
  x: number;
  y: number;
} & (
  | { kind: "active"; sessionId: string; sessionName: string; exited: boolean }
  | { kind: "inactive" }
);

type BotMenu = { epoch: number; sessionId: string; bots: TelegramBotConfig[] };
type Box = { left: number; top: number; width: number; height: number };

export interface RepositoryPosition {
  closeRepoFlyout: () => void;
  closeReplicaCtxMenu: () => void;
  replicaCtxMenu: Accessor<ReplicaMenuTarget | null>;
  cancelRepoFlyoutClose: () => void;
  repoFlyout: Accessor<{ index: number; sourcePath: string } | null>;
  setRepoFlyoutElement: (el: HTMLDivElement) => void;
  repoFlyoutPos: Accessor<{ x: number; y: number }>;
  cancelReplicaCtxMenuClose: () => void;
  scheduleRepoFlyoutClose: () => void;
  scheduleReplicaCtxMenuClose: () => void;
  repoAnchor: () => HTMLElement | undefined;
  focusRepoTriggerQuietly: (anchor: HTMLElement | undefined) => void;
  openRepoFlyout: (index: number, repo: SessionRepo, anchor: HTMLElement) => void;
  repoFocusSuppressed: () => boolean;
  focusFirstRepoFlyoutItem: () => void;
}

export interface GroupPosition {
  reclampGroupFlyout: () => void;
  reclampReplicaCtxMenu: (expected?: { epoch: number; sessionId: string }) => void;
  resetGroupCreateState: () => void;
  groupFlyoutOpen: Accessor<boolean>;
  setGroupFlyoutElement: (el: HTMLDivElement) => void;
  groupFlyoutPos: Accessor<{ x: number; y: number }>;
  cancelGroupFlyoutClose: () => void;
  cancelReplicaCtxMenuClose: () => void;
  scheduleGroupFlyoutClose: () => void;
  scheduleReplicaCtxMenuClose: () => void;
  closeReplicaCtxMenu: () => void;
  openGroupFlyout: (anchor: HTMLElement) => void;
  activateGroupFlyout: (anchor: HTMLElement) => void;
}

export interface ActionPosition {
  closeReplicaCtxMenu: () => void;
  replicaCtxMenu: Accessor<ReplicaMenuTarget | null>;
  currentMenuEpoch: () => number;
  advanceReplicaCtxMenuEpoch: () => number;
  setReplicaTelegramBotMenu: (value: BotMenu | null) => void;
  reclampReplicaCtxMenu: (expected?: { epoch: number; sessionId: string }) => void;
  replicaTelegramBotMenu: Accessor<BotMenu | null>;
}

export interface TitlePosition {
  replicaCtxMenu: Accessor<ReplicaMenuTarget | null>;
  closeReplicaCtxMenu: () => void;
  reclampReplicaCtxMenu: (expected?: { epoch: number; sessionId: string }) => void;
}

export interface ReplicaPosition {
  haloOrigin: Accessor<{ el: HTMLElement } | null>;
  haloBox: Accessor<{ clip: Box; row: Box } | null>;
  replicaCtxMenu: Accessor<ReplicaMenuTarget | null>;
  setReplicaMenuElement: (el: HTMLDivElement) => void;
  cancelReplicaCtxMenuClose: () => void;
  scheduleRepoFlyoutClose: () => void;
  scheduleReplicaCtxMenuClose: () => void;
  replicaTelegramBotMenu: Accessor<BotMenu | null>;
  currentMenuEpoch: () => number;
  closeReplicaCtxMenu: () => void;
}

interface MenuPositionProps {
  groupMenuError: Accessor<string>;
  proj: { path: string };
  setGroupCreateWgPath: (value: string | null) => void;
  setGroupCreateName: (value: string) => void;
  setGroupMenuError: (value: string) => void;
}

export function createMenuPosition({
  groupMenuError,
  proj,
  setGroupCreateWgPath,
  setGroupCreateName,
  setGroupMenuError,
}: MenuPositionProps) {
  const [replicaCtxMenu, setReplicaCtxMenu] = createSignal<ReplicaMenuTarget | null>(null);
  const [replicaTelegramBotMenu, setReplicaTelegramBotMenu] = createSignal<BotMenu | null>(
    null,
  );
  let replicaCtxMenuEpoch = 0;
  // The exact row that opened the replica menu. A fresh object per
  // opening is the halo's identity: reclamps rewrite the menu object, so
  // neither the menu nor the geometry can key the halo node.
  const [replicaMenuOrigin, setReplicaMenuOrigin] = createSignal<{ el: HTMLElement } | null>(
    null,
  );
  const [haloBox, setHaloBox] = createSignal<{ clip: Box; row: Box } | null>(null);

  const [groupFlyoutOpen, setGroupFlyoutOpen] = createSignal(false);
  const [groupFlyoutPos, setGroupFlyoutPos] = createSignal({ x: 0, y: 0 });
  let groupFlyoutEl: HTMLDivElement | undefined;
  let groupFlyoutAnchorEl: HTMLElement | undefined;
  let groupFlyoutCloseTimer: number | undefined;

  const [repoFlyout, setRepoFlyout] = createSignal<{
    index: number;
    sourcePath: string;
  } | null>(null);
  const [repoFlyoutPos, setRepoFlyoutPos] = createSignal({ x: 0, y: 0 });
  let repoFlyoutEl: HTMLDivElement | undefined;
  let repoFlyoutAnchorEl: HTMLElement | undefined;
  let repoFlyoutCloseTimer: number | undefined;
  let suppressRepoFocusOpen = false;

  const cancelGroupFlyoutClose = () => {
    if (groupFlyoutCloseTimer === undefined) return;
    window.clearTimeout(groupFlyoutCloseTimer);
    groupFlyoutCloseTimer = undefined;
  };
  const closeGroupFlyout = () => {
    cancelGroupFlyoutClose();
    setGroupFlyoutOpen(false);
    groupFlyoutAnchorEl = undefined;
    groupFlyoutEl = undefined;
  };
  const groupFlyoutHasError = () =>
    !!groupMenuError() || !!workgroupGroupsStore.error(proj.path);
  const scheduleGroupFlyoutClose = () => {
    cancelGroupFlyoutClose();
    if (groupFlyoutHasError()) return;
    groupFlyoutCloseTimer = window.setTimeout(() => {
      groupFlyoutCloseTimer = undefined;
      if (groupFlyoutHasError()) return;
      closeGroupFlyout();
    }, 180);
  };
  const resetGroupCreateState = () => {
    setGroupCreateWgPath(null);
    setGroupCreateName("");
    setGroupMenuError("");
  };
  const resetGroupMenuState = () => {
    resetGroupCreateState();
    closeGroupFlyout();
  };

  let replicaCtxMenuEl: HTMLDivElement | undefined;
  let dismissCtx: ((event?: Event) => void) | null = null;
  let dismissTimer: ReturnType<typeof setTimeout> | undefined;
  let replicaCtxMenuCloseTimer: number | undefined;
  const cancelReplicaCtxMenuClose = () => {
    if (replicaCtxMenuCloseTimer === undefined) return;
    window.clearTimeout(replicaCtxMenuCloseTimer);
    replicaCtxMenuCloseTimer = undefined;
  };

  const advanceReplicaCtxMenuEpoch = () => {
    replicaCtxMenuEpoch += 1;
    setReplicaTelegramBotMenu(null);
    return replicaCtxMenuEpoch;
  };

  const cleanupCtx = () => {
    advanceReplicaCtxMenuEpoch();
    setReplicaMenuOrigin(null);
    cancelReplicaCtxMenuClose();
    if (dismissTimer !== undefined) {
      clearTimeout(dismissTimer);
      dismissTimer = undefined;
    }
    if (dismissCtx) {
      window.removeEventListener("click", dismissCtx);
      window.removeEventListener("contextmenu", dismissCtx);
      window.removeEventListener("keydown", dismissCtx);
      dismissCtx = null;
    }
  };
  onCleanup(cleanupCtx);

  const closeReplicaCtxMenu = () => {
    setReplicaCtxMenu(null);
    cleanupCtx();
  };

  // The halo lives exactly while the replica menu is open, whatever
  // path closes it.
  const haloOrigin = createMemo(() => (replicaCtxMenu() ? replicaMenuOrigin() : null));
  createEffect(
    on(haloOrigin, (o) => {
      if (!o) {
        setHaloBox(null);
        if (replicaMenuOrigin()) setReplicaMenuOrigin(null);
        return;
      }
      let raf: number | undefined;
      let cancelled = false;
      const useAnimationFrame = typeof window.requestAnimationFrame === "function";
      const current = () => !cancelled && haloOrigin() === o;
      const measure = () => {
        if (!current()) return;
        const rect = o.el.getBoundingClientRect();
        if (!o.el.isConnected || rect.width === 0 || rect.height === 0) {
          closeReplicaCtxMenu();
          return;
        }
        let left = 0;
        let top = 0;
        let right = window.innerWidth;
        let bottom = window.innerHeight;
        for (let p = o.el.parentElement; p && p !== document.body; p = p.parentElement) {
          const cs = getComputedStyle(p);
          if (
            cs.overflow === "visible" &&
            cs.overflowX === "visible" &&
            cs.overflowY === "visible"
          )
            continue;
          const r = p.getBoundingClientRect();
          left = Math.max(left, r.left);
          top = Math.max(top, r.top);
          right = Math.min(right, r.right);
          bottom = Math.min(bottom, r.bottom);
        }
        const visible =
          Math.min(right, rect.right) > Math.max(left, rect.left) &&
          Math.min(bottom, rect.bottom) > Math.max(top, rect.top);
        if (!visible) {
          closeReplicaCtxMenu();
          return;
        }
        const next = {
          clip: { left, top, width: right - left, height: bottom - top },
          row: {
            left: rect.left - left,
            top: rect.top - top,
            width: rect.width,
            height: rect.height,
          },
        };
        setHaloBox((previous) =>
          previous?.clip.left === next.clip.left &&
          previous.clip.top === next.clip.top &&
          previous.clip.width === next.clip.width &&
          previous.clip.height === next.clip.height &&
          previous.row.left === next.row.left &&
          previous.row.top === next.row.top &&
          previous.row.width === next.row.width &&
          previous.row.height === next.row.height
            ? previous
            : next,
        );
      };
      const tick = () => {
        if (!current()) return;
        raf = undefined;
        measure();
        if (useAnimationFrame) schedule();
      };
      const schedule = () => {
        if (!current() || raf !== undefined) return;
        raf = useAnimationFrame
          ? window.requestAnimationFrame(tick)
          : window.setTimeout(tick, 0);
      };
      const scrollOpts = { capture: true, passive: true } as const;
      window.addEventListener("scroll", schedule, scrollOpts);
      window.addEventListener("resize", schedule);
      const observer =
        typeof ResizeObserver === "function" ? new ResizeObserver(schedule) : null;
      observer?.observe(o.el);
      onCleanup(() => {
        cancelled = true;
        window.removeEventListener("scroll", schedule, scrollOpts);
        window.removeEventListener("resize", schedule);
        observer?.disconnect();
        if (raf !== undefined) {
          if (useAnimationFrame) window.cancelAnimationFrame(raf);
          else window.clearTimeout(raf);
        }
        setHaloBox(null);
      });
      measure();
      if (useAnimationFrame) schedule();
    }),
  );
  const groupErrorPinned = () => groupFlyoutOpen() && groupFlyoutHasError();
  const scheduleReplicaCtxMenuClose = () => {
    cancelReplicaCtxMenuClose();
    if (groupErrorPinned()) return;
    replicaCtxMenuCloseTimer = window.setTimeout(() => {
      replicaCtxMenuCloseTimer = undefined;
      if (groupErrorPinned()) return;
      closeReplicaCtxMenu();
    }, CONTEXT_MENU_CLOSE_GRACE_MS);
  };

  const positionReplicaCtxMenu = (x: number, y: number) => {
    if (!replicaCtxMenuEl) return;
    const { width, height } = replicaCtxMenuEl.getBoundingClientRect();
    const maxX = Math.max(
      CONTEXT_MENU_VIEWPORT_MARGIN,
      window.innerWidth - width - CONTEXT_MENU_VIEWPORT_MARGIN,
    );
    const maxY = Math.max(
      CONTEXT_MENU_VIEWPORT_MARGIN,
      window.innerHeight - height - CONTEXT_MENU_VIEWPORT_MARGIN,
    );
    setReplicaCtxMenu((current) =>
      current
        ? {
            ...current,
            x: Math.min(Math.max(CONTEXT_MENU_VIEWPORT_MARGIN, x), maxX),
            y: Math.min(Math.max(CONTEXT_MENU_VIEWPORT_MARGIN, y), maxY),
          }
        : current,
    );
  };

  // Defer registration so the opening event cannot dismiss its own menu.
  const listenForDismiss = (dismiss: (event?: Event) => void, origin?: MouseEvent) => {
    dismissCtx = dismiss;
    dismissTimer = setTimeout(() => {
      dismissTimer = undefined;
      if (origin) positionReplicaCtxMenu(origin.clientX, origin.clientY);
      window.addEventListener("click", dismiss);
      window.addEventListener("contextmenu", dismiss);
      window.addEventListener("keydown", dismiss);
    });
  };

  const reclampReplicaCtxMenu = (expected?: { epoch: number; sessionId: string }) => {
    if (!replicaCtxMenu()) return;
    const clamp = () => {
      const menu = replicaCtxMenu();
      if (!menu) return;
      if (
        expected &&
        (replicaCtxMenuEpoch !== expected.epoch ||
          menu.kind !== "active" ||
          menu.sessionId !== expected.sessionId)
      ) {
        return;
      }
      positionReplicaCtxMenu(menu.x, menu.y);
    };
    if (typeof window.requestAnimationFrame === "function") {
      window.requestAnimationFrame(clamp);
      return;
    }
    window.setTimeout(clamp, 0);
  };

  const positionGroupFlyout = (anchor: HTMLElement) => {
    const rect = anchor.getBoundingClientRect();
    const width = groupFlyoutEl?.getBoundingClientRect().width ?? 220;
    const height = groupFlyoutEl?.getBoundingClientRect().height ?? 180;
    let x = rect.right + 4;
    if (x + width + CONTEXT_MENU_VIEWPORT_MARGIN > window.innerWidth) {
      x = rect.left - width - 4;
    }
    const maxX = Math.max(
      CONTEXT_MENU_VIEWPORT_MARGIN,
      window.innerWidth - width - CONTEXT_MENU_VIEWPORT_MARGIN,
    );
    const maxY = Math.max(
      CONTEXT_MENU_VIEWPORT_MARGIN,
      window.innerHeight - height - CONTEXT_MENU_VIEWPORT_MARGIN,
    );
    setGroupFlyoutPos({
      x: Math.min(Math.max(CONTEXT_MENU_VIEWPORT_MARGIN, x), maxX),
      y: Math.min(Math.max(CONTEXT_MENU_VIEWPORT_MARGIN, rect.top), maxY),
    });
  };

  const reclampGroupFlyout = () => {
    const anchor = groupFlyoutAnchorEl;
    if (!anchor || !groupFlyoutOpen()) return;
    const clamp = () => positionGroupFlyout(anchor);
    if (typeof window.requestAnimationFrame === "function") {
      window.requestAnimationFrame(clamp);
      return;
    }
    window.setTimeout(clamp, 0);
  };

  const openGroupFlyout = (anchor: HTMLElement) => {
    closeRepoFlyout(); // Only one flyout at a time
    cancelGroupFlyoutClose();
    groupFlyoutAnchorEl = anchor;
    positionGroupFlyout(anchor);
    setGroupFlyoutOpen(true);
    reclampGroupFlyout();
  };
  const activateGroupFlyout = (anchor: HTMLElement) => {
    closeRepoFlyout(); // The early-return path below skips openGroupFlyout
    if (groupFlyoutOpen() && groupFlyoutAnchorEl === anchor) {
      cancelGroupFlyoutClose();
      positionGroupFlyout(anchor);
      reclampGroupFlyout();
      return;
    }
    openGroupFlyout(anchor);
  };
  onCleanup(cancelGroupFlyoutClose);

  const cancelRepoFlyoutClose = () => {
    if (repoFlyoutCloseTimer === undefined) return;
    window.clearTimeout(repoFlyoutCloseTimer);
    repoFlyoutCloseTimer = undefined;
  };
  const closeRepoFlyout = () => {
    cancelRepoFlyoutClose();
    setRepoFlyout(null);
    repoFlyoutAnchorEl = undefined;
    repoFlyoutEl = undefined;
  };
  const scheduleRepoFlyoutClose = () => {
    cancelRepoFlyoutClose();
    repoFlyoutCloseTimer = window.setTimeout(() => {
      repoFlyoutCloseTimer = undefined;
      closeRepoFlyout();
    }, 180);
  };

  const positionRepoFlyout = (anchor: HTMLElement) => {
    const rect = anchor.getBoundingClientRect();
    const width = repoFlyoutEl?.getBoundingClientRect().width ?? 220;
    const height = repoFlyoutEl?.getBoundingClientRect().height ?? 88;
    let x = rect.right + 4;
    if (x + width + CONTEXT_MENU_VIEWPORT_MARGIN > window.innerWidth) {
      x = rect.left - width - 4;
    }
    const maxX = Math.max(
      CONTEXT_MENU_VIEWPORT_MARGIN,
      window.innerWidth - width - CONTEXT_MENU_VIEWPORT_MARGIN,
    );
    const maxY = Math.max(
      CONTEXT_MENU_VIEWPORT_MARGIN,
      window.innerHeight - height - CONTEXT_MENU_VIEWPORT_MARGIN,
    );
    setRepoFlyoutPos({
      x: Math.min(Math.max(CONTEXT_MENU_VIEWPORT_MARGIN, x), maxX),
      y: Math.min(Math.max(CONTEXT_MENU_VIEWPORT_MARGIN, rect.top), maxY),
    });
  };

  const reclampRepoFlyout = () => {
    const anchor = repoFlyoutAnchorEl;
    if (!anchor?.isConnected || !repoFlyout()) return;
    const clamp = () => {
      if (anchor !== repoFlyoutAnchorEl || !anchor.isConnected || !repoFlyout()) return;
      positionRepoFlyout(anchor);
    };
    if (typeof window.requestAnimationFrame === "function") {
      window.requestAnimationFrame(clamp);
      return;
    }
    window.setTimeout(clamp, 0);
  };

  const openRepoFlyout = (index: number, repo: SessionRepo, anchor: HTMLElement) => {
    closeGroupFlyout(); // mutual exclusion: both flyouts are position:fixed
    cancelRepoFlyoutClose();
    repoFlyoutAnchorEl = anchor;
    positionRepoFlyout(anchor);
    setRepoFlyout({ index, sourcePath: repo.sourcePath });
    reclampRepoFlyout();
  };

  const focusFirstRepoFlyoutItem = () => {
    queueMicrotask(() => repoFlyoutEl?.querySelector("button")?.focus());
  };
  const focusRepoTriggerQuietly = (anchor: HTMLElement | undefined) => {
    if (!anchor?.isConnected) return;
    suppressRepoFocusOpen = true;
    anchor.focus();
    queueMicrotask(() => {
      suppressRepoFocusOpen = false;
    });
  };

  onCleanup(cancelRepoFlyoutClose);
  const currentMenuEpoch = () => replicaCtxMenuEpoch;
  const repoAnchor = () => repoFlyoutAnchorEl;
  const repoFocusSuppressed = () => suppressRepoFocusOpen;
  const setReplicaMenuElement = (el: HTMLDivElement) => {
    replicaCtxMenuEl = el;
  };
  const setGroupFlyoutElement = (el: HTMLDivElement) => {
    groupFlyoutEl = el;
  };
  const setRepoFlyoutElement = (el: HTMLDivElement) => {
    repoFlyoutEl = el;
  };

  return {
    cleanupCtx,
    listenForDismiss,
    setReplicaCtxMenu,
    setReplicaMenuOrigin,
    resetGroupMenuState,
    closeRepoFlyout,
    closeReplicaCtxMenu,
    repositoryPosition: {
      closeRepoFlyout,
      closeReplicaCtxMenu,
      replicaCtxMenu,
      cancelRepoFlyoutClose,
      repoFlyout,
      setRepoFlyoutElement,
      repoFlyoutPos,
      cancelReplicaCtxMenuClose,
      scheduleRepoFlyoutClose,
      scheduleReplicaCtxMenuClose,
      repoAnchor,
      focusRepoTriggerQuietly,
      openRepoFlyout,
      repoFocusSuppressed,
      focusFirstRepoFlyoutItem,
    },
    groupPosition: {
      reclampGroupFlyout,
      reclampReplicaCtxMenu,
      resetGroupCreateState,
      groupFlyoutOpen,
      setGroupFlyoutElement,
      groupFlyoutPos,
      cancelGroupFlyoutClose,
      cancelReplicaCtxMenuClose,
      scheduleGroupFlyoutClose,
      scheduleReplicaCtxMenuClose,
      closeReplicaCtxMenu,
      openGroupFlyout,
      activateGroupFlyout,
    },
    actionPosition: {
      closeReplicaCtxMenu,
      replicaCtxMenu,
      currentMenuEpoch,
      advanceReplicaCtxMenuEpoch,
      setReplicaTelegramBotMenu,
      reclampReplicaCtxMenu,
      replicaTelegramBotMenu,
    },
    titlePosition: {
      replicaCtxMenu,
      closeReplicaCtxMenu,
      reclampReplicaCtxMenu,
    },
    replicaPosition: {
      haloOrigin,
      haloBox,
      replicaCtxMenu,
      setReplicaMenuElement,
      cancelReplicaCtxMenuClose,
      scheduleRepoFlyoutClose,
      scheduleReplicaCtxMenuClose,
      replicaTelegramBotMenu,
      currentMenuEpoch,
      closeReplicaCtxMenu,
    },
  };
}
