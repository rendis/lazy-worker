import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { defaultWhiteboardShortcut, type LauncherShortcut } from "../desktop-types";
import { native } from "../preview/base";
import { call } from "./call";
import { system } from "../system";

export type WhiteboardRect = { x: number; y: number; width: number; height: number };
export type WhiteboardPoint = { x: number; y: number };
export type WhiteboardSurface = "screen" | "board";
export type WhiteboardScreenMode = "draw" | "interact";
export type WhiteboardWorkspaceState = "idle" | "active" | "suspended";

export type WhiteboardDisplayInfo = {
  id: string;
  name: string;
  frame: WhiteboardRect;
  visibleFrame: WhiteboardRect;
  scale: number;
  primary: boolean;
};

export type WhiteboardOverlayPlan =
  | { mode: "hidden" }
  | { mode: "passThrough"; frame: WhiteboardRect }
  | { mode: "interactive"; frame: WhiteboardRect; localOffset: WhiteboardPoint; showBorder: boolean; selectingRegion: boolean; isRegion: boolean };

export type WhiteboardBoardPlan =
  | { kind: "hidden" }
  | { kind: "visible"; frame: WhiteboardRect; expanded: boolean; focused: boolean; contentHidden: boolean };

export type WhiteboardControlsPlan = {
  visible: boolean;
  displayId: string | null;
  surface: WhiteboardSurface;
  screenMode: WhiteboardScreenMode;
  toolbarHidden: boolean;
};

export type WhiteboardHostPlan = {
  workspaceState: WhiteboardWorkspaceState;
  activeSurface: WhiteboardSurface;
  activeDisplay: string | null;
  activeRegion: WhiteboardRect | null;
  capturing: boolean;
  overlays: Record<string, WhiteboardOverlayPlan>;
  board: WhiteboardBoardPlan;
  controls: WhiteboardControlsPlan;
  restorePreviousApp: boolean;
  focusTransferredTo: string | null;
};

export type WhiteboardOverlayUiState = {
  canUndo: boolean;
  canRedo: boolean;
  narrationActive: boolean;
  activeTool: string;
  lastInk: string;
};

export type WhiteboardScreenAction =
  | "moveBar"
  | `captureStart:${string}`
  | `captureEnd:${string}`
  | "captureAccess"
  | "undo"
  | "redo"
  | "narrate"
  | "keys"
  | "more"
  | "clear"
  | "confirmFinish"
  | "revealActiveTool"
  | "toggleMoreMenu"
  | "toggleCaptureMenu"
  | "tool:select"
  | "tool:pen"
  | "tool:pencil"
  | "tool:highlight"
  | "tool:tape"
  | "tool:eraser"
  | "tool:shape"
  | "tool:arrow"
  | "tool:text"
  | "tool:note"
  | "tool:elements"
  | "tool:image"
  | "tool:laser"
  | "tool:focus";

type WhiteboardMove = {
  transfer: number;
  move: {
    fromDisplay: string;
    toDisplay: string;
    transform: { scale: number; offsetX: number; offsetY: number };
  };
  marks: string | null;
};

export type WhiteboardSnapshot = {
  plan: WhiteboardHostPlan;
  displays: WhiteboardDisplayInfo[];
  disconnectedDisplays: [id: string, name: string][];
  hasScreenMarks: boolean;
  /** Marks on the active display, the ones that Clear removes. */
  hasActiveMarks: boolean;
  shortcutRegistered: boolean;
  shortcut: LauncherShortcut;
  /** The keys of Hide and Clear from any app, when macOS gave them to Lazy Worker. */
  hideShortcut: LauncherShortcut | null;
  clearShortcut: LauncherShortcut | null;
  look: "glass" | "blur" | "plain" | null;
  activeBoardId: string | null;
  overlayUi: WhiteboardOverlayUiState;
  controlsFrame: WhiteboardRect | null;
  controlsAbove: boolean;
  /** The center of each button of the bar, from its left edge. */
  controlsAnchors: Record<string, number>;
};

export type WhiteboardStrokeOwner =
  | { surface: "screen"; displayId: string }
  | { surface: "board" };

export type WhiteboardFolder = {
  id: string;
  name: string;
  color?: string | null;
  parentId?: string | null;
  createdAt: number;
  updatedAt: number;
};

export type WhiteboardBoardSummary = {
  id: string;
  title: string;
  folderId: string | null;
  favorite: boolean;
  createdAt: number;
  updatedAt: number;
  lastOpenedAt: number;
  revision: number;
};

export type WhiteboardBoardRecord = {
  summary: WhiteboardBoardSummary;
  document: Record<string, unknown>;
};

export type WhiteboardLibrarySnapshot = {
  folders: WhiteboardFolder[];
  boards: WhiteboardBoardSummary[];
  recents: WhiteboardBoardSummary[];
  favorites: WhiteboardBoardSummary[];
};

export type WhiteboardStoredAsset = {
  id: string;
  uri: string;
  mime: string;
  bytesLen: number;
};

const previewDisplay: WhiteboardDisplayInfo = {
  id: "display-1",
  name: "Preview",
  frame: { x: 0, y: 0, width: 1280, height: 800 },
  visibleFrame: { x: 0, y: 28, width: 1280, height: 772 },
  scale: 2,
  primary: true,
};

const previewNow = Date.now();
let previewGallery: string | null = null;
let previewFolders: WhiteboardFolder[] = [
  { id: "pf-projects", name: "Projects", color: "mint", parentId: null, createdAt: previewNow - 60000, updatedAt: previewNow - 60000 },
  { id: "pf-study", name: "Study", color: "sky", parentId: null, createdAt: previewNow - 30000, updatedAt: previewNow - 30000 },
];
let previewBoards: WhiteboardBoardSummary[] = [
  { id: "pb-1", title: "Architecture", folderId: null, favorite: true, createdAt: previewNow - 10000, updatedAt: previewNow - 10000, lastOpenedAt: previewNow - 10000, revision: 1 },
];

function previewLibrarySnapshot(): WhiteboardLibrarySnapshot {
  return {
    folders: previewFolders.map(f => ({ ...f })),
    boards: previewBoards.map(b => ({ ...b })),
    recents: [...previewBoards].sort((a, b) => b.lastOpenedAt - a.lastOpenedAt),
    favorites: previewBoards.filter(b => b.favorite),
  };
}

function previewSnapshot(): WhiteboardSnapshot {
  return {
    plan: {
      workspaceState: "active",
      activeSurface: "screen",
      activeDisplay: previewDisplay.id,
      activeRegion: null,
      capturing: false,
      overlays: {
        [previewDisplay.id]: {
          mode: "interactive",
          frame: previewDisplay.frame,
          localOffset: { x: 0, y: 0 },
          isRegion: false,
          showBorder: false,
          selectingRegion: false,
        },
      },
      board: { kind: "hidden" },
      controls: {
        visible: true,
        displayId: previewDisplay.id,
        surface: "screen",
        screenMode: new URLSearchParams(location.search).has("interact") ? "interact" : "draw",
        toolbarHidden: false,
      },
      restorePreviousApp: false,
      focusTransferredTo: null,
    },
    displays: [previewDisplay],
    disconnectedDisplays: [],
    hasScreenMarks: false,
    hasActiveMarks: true,
    shortcutRegistered: true,
    shortcut: defaultWhiteboardShortcut,
    hideShortcut: { ...defaultWhiteboardShortcut, key: "h" },
    clearShortcut: { ...defaultWhiteboardShortcut, key: "x" },
    look: "plain",
    activeBoardId: null,
    overlayUi: { canUndo: false, canRedo: false, narrationActive: false, activeTool: "pen", lastInk: "pen" },
    controlsAbove: false,
    controlsAnchors: {},
    controlsFrame: { x: 224, y: 51, width: 832, height: 46 },
  };
}

export const whiteboardBridge = {
  currentWindowLabel(): string {
    if (!native) return "preview";
    return getCurrentWindow().label;
  },
  async startWindowDrag(): Promise<void> {
    if (native) await getCurrentWindow().startDragging();
  },
  async onWhiteboardDeleted(handler: (id: string) => void): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen<string>("whiteboard-board-deleted", event => handler(event.payload));
  },
  async onWhiteboardRenamed(handler: (board: { id: string; title: string }) => void): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen<{ id: string; title: string }>("whiteboard-board-renamed", event => handler(event.payload));
  },
  async onWhiteboardLibraryChanged(handler: () => void): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen("whiteboard-library-changed", handler);
  },
  async onWhiteboardBoardCloseRequest(handler: () => void): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen("whiteboard-board-close-request", handler);
  },
  async onWhiteboardBeforeQuit(save: () => Promise<boolean>): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen<number>("whiteboard-before-quit", async ({ payload: serial }) => {
      const saved = await save().catch(() => false);
      await call("replyWhiteboardQuit", { serial, saved });
    });
  },
  async onWhiteboardState(handler: (snapshot: WhiteboardSnapshot) => void): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen<WhiteboardSnapshot>("whiteboard-state", event => handler(event.payload));
  },
  async onWhiteboardScreenCaptureRequest(
    handler: (payload: { scope: "whole" | "current" | "select" }) => void,
  ): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen<{ scope: "whole" | "current" | "select" }>("whiteboard-screen-capture-request", event =>
      handler(event.payload),
    );
  },
  async onWhiteboardScreenAction(
    handler: (payload: { action: WhiteboardScreenAction }) => void,
  ): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen<{ action: WhiteboardScreenAction }>("whiteboard-screen-action", event => handler(event.payload));
  },
  async onWhiteboardCtrlHints(handler: (payload: { active: boolean }) => void): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen<{ active: boolean }>("whiteboard-ctrl-hints", event => handler(event.payload));
  },
  async getWhiteboardState(): Promise<WhiteboardSnapshot> {
    if (native) return call("getWhiteboardState");
    return previewSnapshot();
  },
  async startWhiteboardScreen(): Promise<WhiteboardSnapshot> {
    if (native) return call("startWhiteboardScreen");
    return previewSnapshot();
  },
  async openWhiteboardBoard(floating = true, boardId: string | null = null): Promise<WhiteboardSnapshot> {
    if (native) return call("openWhiteboardBoard", { floating, boardId });
    return previewSnapshot();
  },
  async switchWhiteboardSurface(surface: WhiteboardSurface): Promise<WhiteboardSnapshot> {
    if (native) return call("switchWhiteboardSurface", { surface });
    return previewSnapshot();
  },
  async toggleWhiteboardBoardExpanded(): Promise<WhiteboardSnapshot> {
    if (native) return call("toggleWhiteboardBoardExpanded");
    return previewSnapshot();
  },
  async setWhiteboardScreenMode(mode: WhiteboardScreenMode): Promise<WhiteboardSnapshot> {
    if (native) return call("setWhiteboardScreenMode", { mode });
    return previewSnapshot();
  },
  async toggleWhiteboardContentHidden(): Promise<WhiteboardSnapshot> {
    if (native) return call("toggleWhiteboardContentHidden");
    return previewSnapshot();
  },
  async toggleWhiteboardToolbarHidden(): Promise<WhiteboardSnapshot> {
    if (native) return call("toggleWhiteboardToolbarHidden");
    return previewSnapshot();
  },
  async beginWhiteboardRegion(): Promise<WhiteboardSnapshot> {
    if (native) return call("beginWhiteboardRegion");
    return previewSnapshot();
  },
  async confirmWhiteboardRegion(rect: WhiteboardRect): Promise<WhiteboardSnapshot> {
    if (native) return call("confirmWhiteboardRegion", { rect });
    return previewSnapshot();
  },
  async cancelWhiteboardRegion(): Promise<WhiteboardSnapshot> {
    if (native) return call("cancelWhiteboardRegion");
    return previewSnapshot();
  },
  async setWhiteboardScopeFull(): Promise<WhiteboardSnapshot> {
    if (native) return call("setWhiteboardScopeFull");
    return previewSnapshot();
  },
  async setWhiteboardStrokeActive(owner: WhiteboardStrokeOwner | null): Promise<WhiteboardSnapshot> {
    if (native) return call("setWhiteboardStrokeActive", { owner });
    return previewSnapshot();
  },
  async setWhiteboardDisplayMarks(displayId: string, hasMarks: boolean): Promise<WhiteboardSnapshot> {
    if (native) return call("setWhiteboardDisplayMarks", { displayId, hasMarks });
    return previewSnapshot();
  },
  async onWhiteboardMove(handler: (payload: WhiteboardMove) => void): Promise<UnlistenFn> {
    if (!native) return () => {};
    return listen<WhiteboardMove>("whiteboard-move", event => handler(event.payload));
  },
  async reassignWhiteboardDisplay(fromDisplay: string, toDisplay: string, transfer?: number, marks?: string): Promise<void> {
    if (native) await call("reassignWhiteboardDisplay", { fromDisplay, toDisplay, transfer, marks });
  },
  async finishWhiteboardScreen(): Promise<WhiteboardSnapshot> {
    if (native) return call("finishWhiteboardScreen");
    return previewSnapshot();
  },
  async finishWhiteboardAll(): Promise<WhiteboardSnapshot> {
    if (native) return call("finishWhiteboardAll");
    return previewSnapshot();
  },
  async listWhiteboardLibrary(automatic = false): Promise<WhiteboardLibrarySnapshot> {
    if (native) return call("listWhiteboardLibrary", { automatic });
    return previewLibrarySnapshot();
  },
  async searchWhiteboardTitles(query: string): Promise<WhiteboardBoardSummary[]> {
    if (native) return call("searchWhiteboardTitles", { query });
    const q = query.trim().toLowerCase();
    return previewBoards.filter(b => b.title.toLowerCase().includes(q));
  },
  async createWhiteboardFolder(
    name: string,
    color: string | null = null,
    parentId: string | null = null,
  ): Promise<WhiteboardFolder> {
    if (native) return call("createWhiteboardFolder", { name, color, parentId });
    const now = Date.now();
    const created: WhiteboardFolder = {
      id: `pf-${Math.random().toString(36).slice(2, 8)}`,
      name,
      color,
      parentId,
      createdAt: now,
      updatedAt: now,
    };
    previewFolders.push(created);
    return created;
  },
  async moveWhiteboardFolder(id: string, parentId: string | null): Promise<WhiteboardFolder> {
    if (native) return call("moveWhiteboardFolder", { id, parentId });
    const now = Date.now();
    const existing = previewFolders.find(f => f.id === id);
    if (existing) {
      existing.parentId = parentId;
      existing.updatedAt = now;
      return { ...existing };
    }
    return { id, name: "Folder", parentId, createdAt: now, updatedAt: now };
  },
  async renameWhiteboardFolder(id: string, name: string, color: string | null = null): Promise<WhiteboardFolder> {
    if (native) return call("renameWhiteboardFolder", { id, name, color });
    const now = Date.now();
    const existing = previewFolders.find(f => f.id === id);
    if (existing) {
      existing.name = name;
      existing.color = color;
      existing.updatedAt = now;
      return { ...existing };
    }
    return { id, name, color, createdAt: now, updatedAt: now };
  },
  async deleteWhiteboardFolder(id: string): Promise<WhiteboardLibrarySnapshot> {
    if (native) return call("deleteWhiteboardFolder", { id });
    const deleted = previewFolders.find(f => f.id === id);
    const reparent = deleted?.parentId ?? null;
    previewFolders = previewFolders
      .filter(f => f.id !== id)
      .map(f => ((f.parentId ?? null) === id ? { ...f, parentId: reparent } : f));
    previewBoards = previewBoards.map(b => (b.folderId === id ? { ...b, folderId: reparent } : b));
    return previewLibrarySnapshot();
  },
  async createWhiteboardBoard(
    title: string,
    folderId: string | null = null,
    paper?: { color: string; pattern: "dots" | "plain" | "grid" },
  ): Promise<WhiteboardBoardRecord> {
    if (native) return call("createWhiteboardBoard", { title, folderId, paper });
    const now = Date.now();
    const summary: WhiteboardBoardSummary = {
      id: `pb-${Math.random().toString(36).slice(2, 8)}`,
      title,
      folderId,
      favorite: false,
      createdAt: now,
      updatedAt: now,
      lastOpenedAt: now,
      revision: 1,
    };
    previewBoards.push(summary);
    return {
      summary,
      document: { name: title, objects: [], paper: paper ?? { color: "#f9f8ed", pattern: "dots" }, viewport: { x: 0, y: 0, zoom: 1 }, nextCreatedSeq: 1 },
    };
  },
  async openWhiteboardBoardRecord(id: string): Promise<WhiteboardBoardRecord> {
    if (native) return call("openWhiteboardBoardRecord", { id });
    const existing = previewBoards.find(b => b.id === id);
    if (existing) {
      return {
        summary: { ...existing },
        document: { name: existing.title, objects: [], paper: { color: "#f9f8ed", pattern: "dots" }, viewport: { x: 0, y: 0, zoom: 1 }, nextCreatedSeq: 1 },
      };
    }
    return whiteboardBridge.createWhiteboardBoard("Untitled");
  },
  async saveWhiteboardBoard(id: string, expectedRevision: number | null, document: Record<string, unknown>): Promise<WhiteboardBoardSummary> {
    if (native) return call("saveWhiteboardBoard", { id, expectedRevision, document });
    const now = Date.now();
    return {
      id,
      title: typeof document.name === "string" ? document.name : "Untitled",
      folderId: null,
      favorite: false,
      createdAt: now,
      updatedAt: now,
      lastOpenedAt: now,
      revision: (expectedRevision ?? 0) + 1,
    };
  },
  async updateWhiteboardBoardMeta(
    id: string,
    patch: { title?: string; folderId?: string | null; favorite?: boolean },
  ): Promise<WhiteboardBoardSummary> {
    if (native) return call("updateWhiteboardBoardMeta", { id, ...patch });
    const now = Date.now();
    const existing = previewBoards.find(b => b.id === id);
    if (existing) {
      if (patch.title !== undefined) existing.title = patch.title;
      if (patch.folderId !== undefined) existing.folderId = patch.folderId;
      if (patch.favorite !== undefined) existing.favorite = patch.favorite;
      existing.updatedAt = now;
      return { ...existing };
    }
    return {
      id,
      title: patch.title ?? "Untitled",
      folderId: patch.folderId ?? null,
      favorite: patch.favorite ?? false,
      createdAt: now,
      updatedAt: now,
      lastOpenedAt: now,
      revision: 1,
    };
  },
  async deleteWhiteboardBoard(id: string): Promise<WhiteboardLibrarySnapshot> {
    if (native) return call("deleteWhiteboardBoard", { id });
    previewBoards = previewBoards.filter(b => b.id !== id);
    return previewLibrarySnapshot();
  },
  async storeWhiteboardAsset(dataBase64: string): Promise<WhiteboardStoredAsset> {
    if (native) return call("storeWhiteboardAsset", { dataBase64 });
    return { id: "preview-asset", uri: "board-asset://preview-asset", mime: "image/png", bytesLen: 0 };
  },
  async importWhiteboardFile(dataBase64: string, folderId: string | null = null): Promise<WhiteboardBoardRecord> {
    if (native) return call("importWhiteboardFile", { dataBase64, folderId });
    return whiteboardBridge.createWhiteboardBoard("Imported");
  },
  async storeWhiteboardScreenAsset(dataBase64: string): Promise<WhiteboardStoredAsset> {
    return call("storeWhiteboardScreenAsset", { dataBase64 });
  },
  async recognizeWhiteboardInk(width: number, height: number, pixelsBase64: string): Promise<string> {
    return call("recognizeWhiteboardInk", { width, height, pixelsBase64 });
  },
  /** Whether the system has a window to share a picture with an app or a person: no desktop of Linux has one. */
  sharesPictures: system.name !== "linux",
  async shareWhiteboardImage(pngBase64: string): Promise<void> {
    if (native) return call("shareWhiteboardImage", { pngBase64 });
    const bytes = Uint8Array.from(atob(pngBase64), c => c.charCodeAt(0));
    const files = [new File([bytes], "capture.png", { type: "image/png" })];
    if (!navigator.canShare?.({ files })) throw new Error("shareUnavailable");
    await navigator.share({ files });
  },
  async copyWhiteboardImage(pngBase64: string): Promise<void> {
    if (native) await call("copyWhiteboardImage", { pngBase64 });
  },
  async captureWhiteboardScreen(rect: WhiteboardRect | null = null): Promise<{ pngBase64: string; rect: WhiteboardRect }> {
    if (native) return call("captureWhiteboardScreen", { rect });
    return { pngBase64: "", rect: rect ?? { x: 0, y: 0, width: 1280, height: 800 } };
  },
  async saveWhiteboardPng(pngBase64: string, suggestedName: string): Promise<{ saved: boolean }> {
    if (native) return call("saveWhiteboardPng", { pngBase64, suggestedName });
    return { saved: false };
  },
  async saveWhiteboardExportFile(id: string, suggestedName: string): Promise<{ saved: boolean }> {
    if (native) return call("saveWhiteboardExportFile", { id, suggestedName });
    return { saved: false };
  },
  async requestWhiteboardScreenCapture(scope: "whole" | "current" | "select"): Promise<void> {
    if (native) await call("requestWhiteboardScreenCapture", { scope });
  },
  async requestWhiteboardScreenAction(action: WhiteboardScreenAction): Promise<void> {
    if (native) await call("requestWhiteboardScreenAction", { action });
  },
  async setWhiteboardOverlayUi(
    canUndo: boolean,
    canRedo: boolean,
    narrationActive: boolean,
    activeTool?: string,
    lastInk?: string,
  ): Promise<void> {
    if (native) await call("setWhiteboardOverlayUi", { canUndo, canRedo, narrationActive, activeTool, lastInk });
  },
  async resizeWhiteboardControls(
    width: number,
    height: number,
    direction?: "left" | "right" | "up" | "down",
    anchors?: Record<string, number>,
  ): Promise<void> {
    if (native) await call("resizeWhiteboardControls", { width, height, direction, anchors });
  },
  async setWhiteboardCtrlHints(active: boolean): Promise<void> {
    if (native) await call("setWhiteboardCtrlHints", { active });
  },
  async fetchWhiteboardImage(url: string): Promise<Blob> {
    if (!native) throw new Error("whiteboardImageDownloadFailed");
    const { dataBase64, mime } = await call<{ dataBase64: string; mime: string }>("fetchWhiteboardImage", { url });
    const binary = atob(dataBase64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    return new Blob([bytes], { type: mime });
  },
  async readWhiteboardGallery(): Promise<string | null> {
    return native ? call<string | null>("readWhiteboardGallery") : previewGallery;
  },
  async writeWhiteboardGallery(json: string): Promise<void> {
    if (native) await call("writeWhiteboardGallery", { json });
    else previewGallery = json;
  },
  async saveWhiteboardPreview(id: string, pngBase64: string): Promise<void> {
    if (native) await call("saveWhiteboardPreview", { id, pngBase64 });
  },
};
