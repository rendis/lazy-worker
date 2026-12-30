// The Boards checks of `npm run test:ui`: the library in the panel, and the board window over a fake host, so what the
// host says (a deleted board, a new title, a state) reaches the page in the order the test chooses.

export const WORDS = {
  en: { newBoard: "New board", rename: "Rename", moveTo: "Move to…", remove: "Delete", favorites: "Favorites", star: "Add to favorites", noFavorites: "No favorite boards yet", discard: "Discard", controls: "Screen annotation controls", cleared: "Annotations cleared", undo: "Undo", more: ["Open board", "Draw only in an area", "Capture", "Narration", "More tools", "Actions & shortcuts"], hidden: "turn off “Hide Lazy Worker”", turnOff: "Turn off and open", stop: "stop recording", recording: "Recording", quit: "quit", cancel: "Cancel", off: "turn off keep awake", awake: "Keep awake" },
  es: { newBoard: "Nueva pizarra", rename: "Cambiar nombre", moveTo: "Mover a…", remove: "Eliminar", favorites: "Favoritas", star: "Añadir a favoritas", noFavorites: "Aún no hay pizarras favoritas", discard: "Descartar", controls: "Controles de anotación en pantalla", cleared: "Anotaciones vaciadas", undo: "Deshacer", more: ["Abrir pizarra", "Dibujar solo en un área", "Capturar", "Narración", "Más herramientas", "Acciones y atajos"], hidden: "apaga «Ocultar Lazy Worker»", turnOff: "Apagar y abrir", stop: "detener grabando", recording: "Grabando", quit: "cerrar", cancel: "Cancelar", off: "apagar mantener despierto", awake: "Mantener despierto" },
};

async function checkLibrary({ context, base, assert, waitForBoot, attachErrorGuards, words }) {
  const page = await context.newPage();
  attachErrorGuards(page);
  page.setDefaultTimeout(5000);
  await page.goto(`${base}/`);
  await waitForBoot(page);
  await page.locator('.sidebar [data-view="whiteboard"]').click();
  const boards = page.locator("[data-board-id]");
  const folders = page.locator("[data-folder-id]");
  await boards.first().waitFor();
  const title = page.locator(".wb-tile-board .wb-tile-title");
  const focused = () => page.evaluate(() => document.activeElement?.getAttribute("aria-label") || document.activeElement?.textContent?.trim() || document.activeElement?.tagName);
  const nameWindow = page.locator("#wb-name-window[data-open]");
  const submitTwice = () => page.evaluate(() => {
    const form = document.querySelector("#wb-name-form");
    form.requestSubmit();
    form.requestSubmit();
  });

  // The focus stays where the person works.
  await page.getByRole("tab", { name: words.favorites }).focus();
  await page.keyboard.press("Enter");
  assert(await focused() === words.favorites, "a tab keeps the focus after it is chosen");
  await page.locator(".wb-fav-btn").first().focus();
  await page.keyboard.press("Enter");
  await page.locator(".empty-state", { hasText: words.noFavorites }).waitFor();
  await page.getByRole("tab").first().click();
  const star = page.locator(".wb-fav-btn").first();
  await star.focus();
  await page.keyboard.press("Enter");
  await page.locator('.wb-fav-btn[aria-pressed="true"]').waitFor();
  assert(await star.evaluate(node => node === document.activeElement), "the star of a tile that changed keeps the focus");

  // One press, one board.
  await page.getByRole("button", { name: words.newBoard }).dblclick();
  await page.waitForFunction(() => document.querySelectorAll("[data-board-id]").length > 1);
  await page.waitForTimeout(100);
  assert(await boards.count() === 2, "a double click on New board makes one board");

  // The More menu by keyboard, and the window that names a board.
  const old = page.locator('[data-board-id="pb-1"]');
  const more = old.locator(".more-menu > .tip > button");
  await more.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowDown");
  assert(await focused() === words.rename, "the arrows move through the More menu");
  await page.keyboard.press("Escape");
  assert(await more.evaluate(node => node === document.activeElement), "Escape gives the focus back to More");
  await more.click();
  await old.locator(".menu-item", { hasText: words.rename }).click();
  await nameWindow.waitFor();
  await page.keyboard.press("Meta+k");
  assert(await page.locator("#jump-window[data-open]").count() === 0, "search does not open under the window of a board");
  await page.keyboard.type("Zeta plan");
  await page.keyboard.press("Enter");
  await title.filter({ hasText: "Zeta plan" }).waitFor();
  assert(await more.evaluate(node => node === document.activeElement), "the window of a name gives the focus back to its tile");

  // Recents follow the last opening, not the last edit.
  await page.getByRole("tab").nth(2).click();
  assert(await title.last().textContent() === "Zeta plan", "Recents keep the board opened last at the top");
  await page.getByRole("tab").first().click();

  // A folder is made once, and a failure is told in its window.
  const before = await folders.count();
  await page.locator(".wb-toolbar-icon-btn").click();
  await nameWindow.locator("input").fill("Twice");
  await page.evaluate(() => {
    const now = Date.now;
    Date.now = () => { throw "whiteboardStorageFailed"; };
    document.querySelector("#wb-name-form").requestSubmit();
    Date.now = now;
  });
  await nameWindow.getByRole("alert").waitFor();
  await submitTwice();
  await nameWindow.waitFor({ state: "detached" });
  await page.waitForTimeout(100);
  assert(await folders.count() === before + 1, "two sends of the same folder make one");

  // Every place of a long list can be reached.
  for (let i = 0; i < 24; i++) {
    await page.locator(".wb-toolbar-icon-btn").click();
    await nameWindow.locator("input").fill(`Folder ${i}`);
    await page.keyboard.press("Enter");
    await nameWindow.waitFor({ state: "detached" });
  }
  await more.click();
  await old.locator(".menu-item", { hasText: words.moveTo }).click();
  const places = page.locator(".context-menu[data-open]");
  await places.waitFor();
  const box = await places.boundingBox();
  assert(box.y >= 0 && box.y + box.height <= 640, "the list of folders stays inside the window");
  await page.keyboard.press("ArrowUp");
  await page.waitForTimeout(100);
  const last = await places.locator(".menu-item").last().boundingBox();
  assert(last.y + last.height <= 640, "the last folder scrolls into view");
  await page.keyboard.press("Escape");

  // A deleted board leaves the results of a search.
  await page.locator(".wb-search-field input").fill("zeta");
  await page.waitForFunction(() => document.querySelectorAll("[data-board-id]").length === 1);
  await more.click();
  await old.locator(".menu-item", { hasText: words.remove }).click();
  await page.locator(".confirm-card .confirm-yes").click();
  await page.locator("#whiteboard-body .empty-state").waitFor();
  assert(await boards.count() === 0, "a deleted board leaves the results of the search");
  await page.close();
}

/** The host of a board window, as far as the page asks it: what is stored, what was called, and `emit`. */
export function fakeHost(language) {
  const callbacks = new Map();
  const listeners = new Map();
  const board = (id, title) => ({
    summary: { id, title, folderId: null, favorite: false, createdAt: 1, updatedAt: 1, lastOpenedAt: 1, revision: 1 },
    document: { name: title, objects: [], paper: { color: "#f9f8ed", pattern: "dots" }, viewport: { x: 0, y: 0, zoom: 1 }, nextCreatedSeq: 1 },
  });
  const host = window.host = {
    calls: [], records: { a: board("a", "First"), b: board("b", "Second") }, fail: {}, marks: false, active: "a", visible: true,
    names: () => host.calls.map(call => call.command),
    state: () => ({
      plan: { workspaceState: "active", activeSurface: "board", overlays: {}, board: host.visible ? { kind: "visible", expanded: true, contentHidden: false } : { kind: "hidden" }, controls: { visible: false, toolbarHidden: false } },
      displays: [], disconnectedDisplays: [], hasScreenMarks: host.marks, look: "plain", activeBoardId: host.active, overlayUi: {},
    }),
    emit(event, payload) { for (const id of listeners.get(event) ?? []) callbacks.get(id)({ event, id, payload }); },
  };
  const answers = {
    getPreferences: () => ({ language, theme: "light" }),
    getWhiteboardState: () => host.state(),
    openWhiteboardBoardRecord: ({ id }) => host.records[id],
    listWhiteboardLibrary: () => ({ folders: [], boards: [], favorites: [], recents: Object.values(host.records).map(record => record.summary) }),
    createWhiteboardBoard: ({ title }) => (host.records.made = board("made", title)),
    saveWhiteboardBoard: ({ id }) => ({ ...host.records[id].summary, revision: 2 }),
    readWhiteboardGallery: () => null,
  };
  window.isTauri = true;
  let serial = 0;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "whiteboard-board" }, currentWebview: { windowLabel: "whiteboard-board", label: "whiteboard-board" } },
    transformCallback(callback) { callbacks.set(++serial, callback); return serial; },
    async invoke(command, args) {
      if (command === "plugin:event|listen") listeners.set(args.event, [...(listeners.get(args.event) ?? []), args.handler]);
      if (command !== "dispatch") return null;
      const { request } = args;
      host.calls.push(request);
      if (host.fail[request.command]) throw host.fail[request.command];
      return answers[request.command]?.(request.args ?? {}) ?? null;
    },
  };
}

async function checkBoardWindow({ context, base, assert, attachErrorGuards, words, language }) {
  const open = async () => {
    const page = await context.newPage();
    attachErrorGuards(page);
    page.setDefaultTimeout(5000);
    await page.addInitScript(fakeHost, language);
    await page.goto(`${base}/whiteboard-board.html`);
    await page.locator(".wb-pill-title-btn", { hasText: "First" }).waitFor();
    return page;
  };
  const draw = async page => {
    await page.keyboard.press("p");
    await page.mouse.move(300, 250);
    await page.mouse.down();
    await page.mouse.move(420, 300, { steps: 8 });
    await page.mouse.up();
    await page.locator("#surface [data-object]").first().waitFor({ state: "attached" });
  };
  const order = page => page.evaluate(() => window.host.calls.filter(call => /Preview|Finish|finish|openWhiteboardBoardRecord/.test(call.command)).map(call => `${call.command}:${call.args?.boardId ?? call.args?.id ?? ""}`));
  const state = (page, change) => page.evaluate(next => {
    Object.assign(window.host, next);
    window.host.emit("whiteboard-state", window.host.state());
  }, change);

  // The picture of the board is saved before it closes, and before another board takes its place.
  let page = await open();
  await page.waitForTimeout(700);
  await page.evaluate(() => { window.host.calls.length = 0; });
  await draw(page);
  await page.locator('[data-ctrl-key="W"]').click();
  await page.waitForFunction(() => window.host.names().includes("finishWhiteboardAll"));
  assert((await order(page)).join() === "saveWhiteboardPreview:a,finishWhiteboardAll:", `Back saves the picture first: ${await order(page)}`);
  await page.evaluate(() => { window.host.calls.length = 0; });
  await draw(page);
  await state(page, { active: "b" });
  await page.locator(".wb-pill-title-btn", { hasText: "Second" }).waitFor();
  assert((await order(page)).slice(0, 2).join() === "saveWhiteboardPreview:a,openWhiteboardBoardRecord:b", `the picture of the old board is saved before the new one: ${await order(page)}`);

  // The library gives the board a new name.
  await page.evaluate(() => window.host.emit("whiteboard-board-renamed", { id: "b", title: "Renamed" }));
  const title = page.locator(".wb-pill-title-btn", { hasText: "Renamed" });
  await title.waitFor();
  assert(!(await page.evaluate(() => window.host.names())).includes("updateWhiteboardBoardMeta"), "a name that came from the library is not written again");
  await title.click();
  await page.evaluate(() => window.host.emit("whiteboard-board-renamed", { id: "b", title: "Renamed twice" }));
  await page.keyboard.press("Enter");
  await page.locator(".wb-pill-title-btn", { hasText: "Renamed twice" }).waitFor();
  assert(await page.evaluate(() => document.activeElement?.classList.contains("wb-pill-title-btn")), "the name of the board keeps the focus after it is edited");

  // A window that cannot close says so.
  await page.evaluate(() => { window.host.fail.finishWhiteboardAll = "failed"; });
  await page.locator('[data-ctrl-key="W"]').click();
  await page.locator("dialog.wb-error-dialog[open]").waitFor();
  await page.close();

  // A deleted board brings no other one, whichever of the two messages of the host comes first.
  for (const stateFirst of [false, true]) {
    page = await open();
    await draw(page);
    await page.evaluate(first => {
      const { host } = window;
      delete host.records.a;
      host.calls.length = 0;
      host.active = null;
      const gone = () => host.emit("whiteboard-board-deleted", "a");
      const closed = () => { host.visible = false; host.emit("whiteboard-state", host.state()); };
      if (first) closed();
      else host.emit("whiteboard-state", host.state());
      gone();
      if (!first) {
        host.emit("whiteboard-state", host.state());
        closed();
      }
    }, stateFirst);
    await page.waitForTimeout(900);
    const calls = await page.evaluate(() => window.host.names());
    assert(!calls.some(name => /createWhiteboardBoard|openWhiteboardBoardRecord|saveWhiteboard/.test(name)), `a deleted board opens, makes and saves nothing: ${calls}`);
    assert(await page.locator("#surface [data-object]").count() === 0, "a deleted board leaves the canvas");
    assert(await page.locator("dialog[open]").count() === 0, "a deleted board asks nothing");
    // The window works again the next time it opens.
    await state(page, { visible: true });
    await page.locator(".wb-pill-title-btn", { hasText: "Second" }).waitFor();
    await page.close();
  }

  // A board that does not open says so once, and says what failed. A library of a newer version is never written.
  page = await open();
  await page.evaluate(() => { window.host.fail.openWhiteboardBoardRecord = "whiteboardStorageFailed"; });
  await state(page, { active: "b" });
  const dialog = page.locator("dialog.wb-error-dialog[open]");
  await dialog.waitFor();
  await state(page, {});
  await page.waitForTimeout(100);
  assert(await page.evaluate(() => window.host.names().filter(name => name === "openWhiteboardBoardRecord").length) === 2, "a later state does not ask for the failed board again");
  await page.evaluate(() => { window.host.fail = {}; });
  await dialog.locator(".wb-capture-primary").click();
  await page.locator(".wb-pill-title-btn", { hasText: "Second" }).waitFor();
  await page.evaluate(() => { window.host.fail.saveWhiteboardBoard = "whiteboardNewerVersion"; });
  await draw(page);
  await dialog.waitFor();
  assert(await dialog.locator(".wb-capture-primary").count() === 0, "a library of a newer version offers no new try to write");
  await page.close();

  // The one question about the marks of the screen, at Back.
  page = await open();
  await page.evaluate(() => { window.host.marks = true; });
  await page.locator('[data-ctrl-key="W"]').click();
  const card = page.getByRole("alertdialog");
  await card.waitFor();
  await page.keyboard.press("Escape");
  await card.waitFor({ state: "detached" });
  assert(await page.locator('[data-ctrl-key="W"]').evaluate(node => node === document.activeElement), "the question gives the focus back to Back");
  await page.locator('[data-ctrl-key="W"]').click();
  await card.getByRole("button", { name: words.discard }).click();
  await page.waitForFunction(() => window.host.names().includes("finishWhiteboardAll"));
  await page.close();
}

/** The host of the annotation bar and of the launcher: it answers what the page asks and changes its state as the app does. */
export function fakeScreenHost(language) {
  const callbacks = new Map();
  const listeners = new Map();
  const display = { id: "one", name: "One", primary: true, scaleFactor: 2, frame: { x: 0, y: 0, width: 1512, height: 982 }, visibleFrame: { x: 0, y: 37, width: 1512, height: 945 } };
  const keys = key => ({ enabled: true, alt: true, shift: true, cmd: false, ctrl: false, key });
  const host = window.host = {
    calls: [], mode: "draw", marks: true, eye: false, region: null, tool: "pen", sharing: true, selecting: false, disconnected: [], bar: { x: 70, y: 51, width: 900, height: 46 },
    names: () => host.calls.map(call => call.command === "requestWhiteboardScreenAction" ? call.args.action : call.command),
    state: () => ({
      plan: {
        workspaceState: "active", activeSurface: "screen", activeDisplay: "one", activeRegion: host.region, capturing: false,
        overlays: { one: host.eye ? { mode: "hidden" } : host.mode === "draw" ? { mode: "interactive", frame: display.frame, localOffset: { x: 0, y: 0 }, isRegion: !!host.region, showBorder: true, selectingRegion: host.selecting } : { mode: "passThrough", frame: display.frame } },
        board: { kind: "hidden" }, controls: { visible: true, displayId: "one", surface: "screen", screenMode: host.mode, toolbarHidden: false }, restorePreviousApp: false, focusTransferredTo: null,
      },
      displays: [display], disconnectedDisplays: host.disconnected, hasScreenMarks: host.marks, hasActiveMarks: host.marks, shortcutRegistered: true, shortcut: keys("d"), hideShortcut: keys("h"), clearShortcut: keys("x"),
      look: "plain", activeBoardId: null, overlayUi: { canUndo: true, canRedo: false, narrationActive: false, activeTool: host.tool, lastInk: "pen" }, controlsFrame: host.bar, controlsAbove: false, controlsAnchors: {},
    }),
    emit(event, payload) { for (const id of listeners.get(event) ?? []) callbacks.get(id)({ event, id, payload }); },
    change(next) { Object.assign(host, next); host.emit("whiteboard-state", host.state()); return host.state(); },
  };
  const answers = {
    getPreferences: () => ({ language, theme: "dark" }),
    getViewer: () => ({ language, theme: "dark" }),
    getWhiteboardState: () => host.state(),
    getLauncherSnapshot: () => host.launcher,
    setWhiteboardScreenMode: ({ mode }) => host.change(mode === "draw" ? { mode, eye: false } : { mode }),
    toggleWhiteboardContentHidden: () => host.change(host.eye ? { eye: false } : { eye: true, mode: "interact" }),
    requestWhiteboardScreenAction: ({ action }) => {
      if (action === "clear") {
        host.emit("whiteboard-screen-action", { action });
        host.change({ marks: false });
      } else if (action === "undo") host.change({ marks: true });
    },
    openInApp: () => { if (host.sharing) throw "panelHiddenWhileSharing"; },
    setHideWhileSharing: ({ enabled }) => { host.sharing = enabled; },
  };
  window.isTauri = true;
  let serial = 0;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "whiteboard-controls" }, currentWebview: { windowLabel: "whiteboard-controls", label: "whiteboard-controls" } },
    transformCallback(callback) { callbacks.set(++serial, callback); return serial; },
    async invoke(command, args) {
      if (command === "plugin:event|listen") listeners.set(args.event, [...(listeners.get(args.event) ?? []), args.handler]);
      if (command !== "dispatch") return null;
      const { request } = args;
      host.calls.push(request);
      if (host.fail === request.command) throw "failed";
      return answers[request.command]?.(request.args ?? {}) ?? null;
    },
  };
}

/** The annotation bar: the same bar in both modes, and what is used while presenting is one press away. */
async function checkScreenBar({ context, base, assert, attachErrorGuards, words, language }) {
  const page = await context.newPage();
  attachErrorGuards(page);
  page.setDefaultTimeout(5000);
  await page.addInitScript(fakeScreenHost, language);
  await page.goto(`${base}/whiteboard-controls.html`);
  const bar = page.getByRole("toolbar", { name: words.controls });
  await bar.locator('[data-action="draw"][aria-pressed="true"]').waitFor();
  const button = id => bar.locator(`[data-action="${id}"]`);
  const actions = () => bar.locator("[data-action]").evaluateAll(nodes => nodes.map(node => node.dataset.action).join(" "));
  const both = "draw interact";
  assert(await actions() === `${both} tool:select tool:pen tool:eraser tool:shape tool:arrow tool:text tool:note tool:laser undo redo hide clear more finish`, `Draw has the tools between the modes and the rest: ${await actions()}`);
  assert((await bar.locator(".wb-kbd").allInnerTexts()).join(" ") === "⌥⇧D ⌥⇧H ⌥⇧X", "the keys that work from any app stay in sight");
  const { width } = await bar.boundingBox();
  assert(width <= 1008, `the bar fits a small display: ${width}`);
  const sent = await page.waitForFunction(() => window.host.calls.findLast(call => call.command === "resizeWhiteboardControls")?.args);
  const { anchors } = await sent.jsonValue();
  const eraser = await button("tool:eraser").boundingBox();
  assert(Math.abs(anchors["tool:eraser"] - (eraser.x + eraser.width / 2)) <= 1 && anchors["tool:active"] === anchors["tool:pen"], "the bar tells where its tools are");

  // Escape goes back to the apps, with the same bar and no tools on it.
  await page.keyboard.press("Escape");
  await button("interact").and(page.locator('[aria-pressed="true"]')).waitFor();
  assert(await actions() === `${both} hide clear more finish`, `Interact keeps what a presenter needs: ${await actions()}`);

  // Hide keeps the marks and stays lit. Draw shows them again.
  await button("hide").click();
  await button("hide").and(page.locator('[aria-pressed="true"]')).waitFor();
  await button("draw").click();
  await button("hide").and(page.locator('[aria-pressed="false"]')).waitFor();

  // Clear asks nothing and offers to undo it.
  await button("clear").click();
  const offer = page.getByRole("status");
  await offer.waitFor();
  assert((await offer.innerText()).includes(words.cleared) && await button("clear").isDisabled(), "Clear says what it did, and has nothing left to clear");
  await offer.getByRole("button", { name: words.undo }).click();
  await offer.waitFor({ state: "detached" });
  assert(await button("clear").isEnabled(), "Undo brings the marks back");

  // More holds the rest, and what needs the drawing page draws first.
  await button("interact").click();
  await button("more").click();
  const menu = page.getByRole("menu");
  assert((await menu.locator(".wb-sub-label").allInnerTexts()).join() === words.more.join(), `More: ${await menu.locator(".wb-sub-label").allInnerTexts()}`);
  await page.evaluate(() => { window.host.calls.length = 0; });
  await menu.getByRole("menuitem", { name: words.more[3] }).click();
  await page.waitForFunction(() => window.host.names().includes("narrate"));
  assert((await page.evaluate(() => window.host.names())).filter(name => name !== "resizeWhiteboardControls").join() === "setWhiteboardScreenMode,narrate", "Narration draws first");
  await button("more").click();
  await menu.getByRole("menuitem", { name: words.more[2] }).click();
  assert(await menu.getByRole("menuitem").count() === 2, "Capture opens its own choices in the same place");
  await page.keyboard.press("Escape");
  await menu.waitFor({ state: "detached" });
  await page.close();
}

/** The launcher while the panel hides from a shared screen: it says why nothing opened, where that changes, and does it. */
async function checkHiddenPanel({ context, base, assert, attachErrorGuards, words, language }) {
  const page = await context.newPage();
  attachErrorGuards(page);
  page.setDefaultTimeout(5000);
  await page.addInitScript(fakeScreenHost, language);
  await page.addInitScript(() => {
    window.host.launcher = {
      look: "plain", refreshing: false, statuses: Object.fromEntries(["caffeinate", "activity", "proxy", "meetings"].map(id => [id, { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null }])),
      quickStart: { activity: false, caffeinate: false, proxy: false, canStartSelected: false, canStopSelected: false }, meetings: { supported: true, floatingHidden: false, vaultUnlocked: false },
      proxyApps: [], proxyInstalls: {}, providers: [], localActions: [], devices: [], mirrors: [],
    };
  });
  await page.goto(`${base}/launcher.html`);
  await page.locator(".ln-input").fill(language === "es" ? "ajustes" : "settings");
  await page.locator(".ln-row").first().waitFor();
  await page.keyboard.press("Enter");
  const message = page.locator(".ln-feedback");
  await message.getByText(words.hidden).waitFor();
  await message.getByRole("button", { name: words.turnOff }).click();
  await page.waitForFunction(() => window.host.names().filter(name => name === "openInApp").length === 2);
  const order = await page.evaluate(() => window.host.names().filter(name => /openInApp|setHideWhileSharing/.test(name)).join());
  assert(order === "openInApp,setHideWhileSharing,openInApp", `the button turns the hiding off and opens what was asked: ${order}`);
  assert(!await message.getByText(words.hidden).isVisible() && !await page.locator(".ln-feedback-action").isVisible(), "the message leaves once it opened");
  await page.close();
}

/** What turns off, closes or stops something waits 3 seconds in the launcher and in Cmd+K: the same press cancels it, leaving runs it. */
export async function checkWaits({ context, base, assert, waitForBoot, attachErrorGuards, words, language }) {
  const snapshot = {
    look: "plain", refreshing: false, statuses: Object.fromEntries(["caffeinate", "activity", "proxy", "meetings"].map(id => [id, { mode: id === "caffeinate" ? "manual" : "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null }])),
    quickStart: { activity: false, caffeinate: false, proxy: false, canStartSelected: false, canStopSelected: false },
    meetings: { supported: true, floatingHidden: false, vaultUnlocked: false, recording: { id: "r", paused: false, seconds: 40 } },
    proxyApps: [], proxyInstalls: {}, providers: [], localActions: [], mirrors: [],
    devices: [{ id: "mini", name: "Mac Mini", kind: "desktop", online: true, pinnedApps: [], loading: false, capabilities: ["applications"], shellActive: false, apps: [{ bundleId: "t", name: "Teams", version: "1", open: true }], actions: [], remotePower: false, providers: [] }],
  };
  const page = await context.newPage();
  attachErrorGuards(page);
  page.setDefaultTimeout(5000);
  await page.addInitScript(fakeScreenHost, language);
  await page.addInitScript(next => { window.host.launcher = next; }, snapshot);
  await page.goto(`${base}/launcher.html`);
  const input = page.locator(".ln-input");
  const waiting = page.locator('.ln-act[data-waiting="true"]');
  // What the page asked the app to do, by its own name when it is for another device.
  const sent = () => page.evaluate(() => window.host.calls.map(call => call.args?.request?.command ?? call.command)
    .filter(name => ["stopMeetingRecording", "quitApplication", "setToolActive", "openApplication", "hideLauncher"].includes(name)).join());
  const ready = async (query, title) => {
    await input.fill(query);
    const row = page.locator('.ln-row[aria-selected="true"]', { hasText: title });
    await row.waitFor();
    // "Stop" marks Pause first, which can be taken back: Stop is one Tab away.
    if (title === words.recording) await page.keyboard.press("Tab");
    await row.locator('.ln-act[data-tone="danger"][data-active="true"]').waitFor();
    await page.waitForTimeout(250);
    await page.evaluate(() => { window.host.calls.length = 0; });
  };
  const enter = () => page.keyboard.press("Enter");
  const quit = [`${words.quit} teams`, "Teams"];
  for (const [query, title] of [[words.stop, words.recording], quit, [words.off, words.awake]]) {
    await ready(query, title);
    const active = page.locator('.ln-row[aria-selected="true"] .ln-act[data-active="true"]');
    const before = await active.getAttribute("aria-label");
    const height = (await page.locator(".ln-row").first().boundingBox()).height;
    await enter();
    await waiting.waitFor();
    assert(await waiting.getAttribute("aria-label") === words.cancel && await waiting.locator(".ln-wait").count() === 1, `the button of ${title} turns into Cancel over its bar`);
    assert((await page.locator(".ln-spoken").textContent()).includes(title), "a screen reader hears what waits");
    // A held key is the same press, and rows that are drawn again keep the wait.
    await input.dispatchEvent("keydown", { key: "Enter", repeat: true, bubbles: true });
    await page.evaluate(() => window.host.emit("launcher-updated", null));
    await page.waitForTimeout(250);
    assert(await waiting.count() === 1 && await sent() === "", `${title} waits: ${await sent()}`);
    assert((await page.locator(".ln-row").first().boundingBox()).height === height, "the row keeps its height");
    await enter();
    assert(await waiting.count() === 0 && await active.getAttribute("aria-label") === before, "the same press cancels it and gives the button back");
    await page.waitForTimeout(250);
    assert(await page.locator(".ln-old, .ln-wait").count() === 0, "nothing of the change stays on the button");
  }
  await page.waitForTimeout(3000);
  assert(await sent() === "", `what was canceled never runs: ${await sent()}`);

  // At its time it runs once, also after the person typed something else.
  await ready(...quit);
  const from = Date.now();
  await enter();
  await input.fill("zzzz");
  await page.waitForFunction(() => window.host.names().includes("remoteCall"));
  assert(Date.now() - from > 2800 && await sent() === "quitApplication", `it runs at its time, once: ${await sent()}`);

  // Leaving runs it at once: with Esc, or when the launcher closes by itself. So does running something else, after it.
  for (const [query, title, command] of [[words.stop, words.recording, "stopMeetingRecording"], [...quit, "quitApplication"], [words.off, words.awake, "setToolActive"]]) {
    await ready(query, title);
    await enter();
    await page.keyboard.press("Escape");
    await page.waitForTimeout(100);
    assert((await sent()).split(",").sort().join() === [command, "hideLauncher"].sort().join(), `Esc leaves, so ${command} runs: ${await sent()}`);
  }
  await ready(...quit);
  await enter();
  await page.evaluate(() => window.host.emit("launcher-closed", null));
  await page.waitForTimeout(100);
  assert(await sent() === "quitApplication", `a press outside leaves, so it runs: ${await sent()}`);
  await ready(...quit);
  await enter();
  await page.keyboard.press("Shift+Tab");
  await enter();
  await page.waitForTimeout(150);
  // Opening an app over there shows nothing here, so the launcher stays and says that it did.
  assert(await sent() === "quitApplication,openApplication", `what waits runs before the next action, and the launcher stays: ${await sent()}`);
  assert((await page.locator('.ln-feedback[data-tone="ok"]').innerText()).includes("Teams"), "the launcher says that the app opens on the other device");

  // The button never jumps to its new width: it goes from the one it had to the one it will have, also from a lone icon.
  const widths = () => page.evaluate(() => {
    const button = document.querySelector('.ln-row[aria-selected="true"] .ln-act[data-active="true"]');
    const change = button.getAnimations().find(item => item.effect.getKeyframes().some(frame => frame.width));
    return change?.effect.getKeyframes().map(frame => Math.round(parseFloat(frame.width)));
  });
  const width = async () => Math.round((await page.locator('.ln-row[aria-selected="true"] .ln-act[data-active="true"]').boundingBox()).width);
  await input.fill("teams");
  await page.waitForTimeout(250);
  await page.locator('.ln-row[aria-selected="true"] .ln-act[data-tone="danger"]').click();
  let change = await widths();
  await page.waitForTimeout(350);
  assert(change?.[0] === 28 && change[1] === await width(), `the icon opens into Cancel: ${change} to ${await width()}`);
  const canceling = await width();
  await enter();
  change = await widths();
  await page.waitForTimeout(350);
  assert(change?.[0] === canceling && change[1] === await width(), `Cancel goes back to its words: ${change} to ${await width()}`);

  // With the pointer, a double click is one press.
  await ready(...quit);
  await page.locator('.ln-row[aria-selected="true"] .ln-act[data-tone="danger"]').dblclick();
  assert(await waiting.count() === 1, "a double click does not cancel what it started");
  await page.waitForTimeout(600);
  await waiting.click();
  assert(await waiting.count() === 0 && await sent() === "", "another click cancels it");
  // What failed after the launcher closed is said when it opens again.
  await ready(...quit);
  await enter();
  await page.evaluate(() => { window.host.fail = "remoteCall"; window.host.emit("launcher-closed", null); });
  await page.waitForTimeout(150);
  await page.evaluate(() => window.host.emit("launcher-opened", null));
  await page.locator('.ln-feedback[data-tone="error"]').waitFor();
  await page.close();

  const panel = await context.newPage();
  attachErrorGuards(panel);
  panel.setDefaultTimeout(5000);
  await panel.goto(`${base}/`);
  await waitForBoot(panel);
  await panel.keyboard.press("Meta+k");
  const search = panel.locator("#jump-window input");
  const own = panel.locator('#jump-window .ln-act[data-tone="danger"][data-active="true"]');
  const there = panel.locator('#jump-window .ln-act[data-waiting="true"]');
  await search.fill(`${words.quit} teams`);
  await own.waitFor();
  await panel.keyboard.press("Enter");
  await there.waitFor();
  await panel.keyboard.press("Enter");
  assert(await there.count() === 0 && await own.count() === 1, "Cmd+K cancels with the same press");
  await panel.keyboard.press("Enter");
  await there.waitFor();
  await panel.keyboard.press("Escape");
  await panel.locator("#jump-window").waitFor({ state: "hidden" });
  await panel.waitForTimeout(200);
  await panel.keyboard.press("Meta+k");
  await search.fill("teams");
  await panel.locator("#jump-window .ln-row", { hasText: "Teams" }).first().waitFor();
  await panel.waitForTimeout(150);
  assert(!(await panel.locator("#jump-window .ln-row", { hasText: "Mac Mini" }).first().locator('.ln-act[data-tone="danger"]').count()), "closing Cmd+K ran what waited");
  await panel.close();
}

/** Every panel opens where its own bars leave room: on the screen, where the main bar is another window over this one, and on a board. */
export async function checkPanelSides({ context, base, assert, attachErrorGuards, language }) {
  /** What a panel covers of the bars it came from, or how it leaves the window. */
  const covers = (page, panel, bar) => page.evaluate(([panel, bar]) => {
    const node = document.querySelector(panel);
    if (!node || node.hidden) return "nothing opened";
    for (const motion of document.getAnimations()) motion.finish();
    const box = node.getBoundingClientRect();
    if (box.top < 0 || box.left < 0 || box.bottom > innerHeight || box.right > innerWidth) return "the edge of the window";
    const bars = [["the main bar", bar ?? document.querySelector("#tools").getBoundingClientRect()]];
    for (const id of ["quick", "context"]) {
      const other = document.getElementById(id);
      if (id !== node.id && !other.hidden) bars.push([`#${id}`, other.getBoundingClientRect()]);
    }
    return bars.find(([, r]) => r.width && r.x < box.right - 1 && r.x + r.width > box.left + 1 && r.y < box.bottom - 1 && r.y + r.height > box.top + 1)?.[0] ?? "";
  }, [panel, bar]);
  const faults = [];
  const see = async (page, where, panel, bar) => {
    const covered = await covers(page, panel, bar);
    if (covered) faults.push(`${where}: ${panel} is over ${covered}`);
  };
  /** Opens every panel of the strip of options, one after the other. */
  const openAll = async (page, strip, where, bar) => {
    const openers = page.locator(`${strip} :is([data-picker], .eraser-size[aria-pressed="true"], [data-command="style"], [data-command="actions"])`);
    for (let i = 0; i < await openers.count(); i++) {
      const name = await openers.nth(i).evaluate(node => node.dataset.picker || node.dataset.command || "diameter");
      await openers.nth(i).evaluate(node => node.click());
      await see(page, `${where} ${name}`, "#options", bar);
      await page.keyboard.press("Escape");
    }
  };

  for (const size of [{ width: 1040, height: 640 }, { width: 1512, height: 982 }]) {
    const page = await context.newPage();
    attachErrorGuards(page);
    page.setDefaultTimeout(5000);
    await page.setViewportSize(size);
    await page.addInitScript(fakeScreenHost, language);
    await page.addInitScript(() => {
      const { metadata } = window.__TAURI_INTERNALS__;
      metadata.currentWindow.label = metadata.currentWebview.label = metadata.currentWebview.windowLabel = "whiteboard-overlay-one";
    });
    await page.goto(`${base}/whiteboard-overlay.html`);
    await page.waitForFunction(() => window.host.names().includes("setWhiteboardOverlayUi"));
    const run = action => page.evaluate(name => window.host.emit("whiteboard-screen-action", { action: name }), action);
    await run("tool:pen");
    for (const y of [51, 160, size.height / 2 - 60, size.height / 2 + 20, size.height - 160, size.height - 60]) {
      const bar = { x: 70, y, width: 900, height: 46 };
      const at = `screen ${size.height}, bar at ${y}`;
      await page.evaluate(next => window.host.change({ bar: next }), bar);
      await see(page, `${at}, moved`, "#quick", bar);
      for (const tool of ["pen", "eraser", "shape", "arrow", "text", "note", "laser", "focus"]) {
        await run(`tool:${tool}`);
        if (await page.evaluate(() => document.querySelector("#quick").hidden)) await run(`tool:${tool}`);
        await see(page, `${at}, ${tool}`, "#quick", bar);
        await openAll(page, "#quick", `${at}, ${tool}`, bar);
      }
      for (const panel of ["more", "keys"]) {
        await run(panel);
        await see(page, `${at}, ${panel}`, "#options", bar);
        await page.keyboard.press("Escape");
      }

      // A mark near the bar: its own strip, the panels of that strip and the menu of the secondary button.
      const mark = { x: 480, y: y > size.height / 2 ? y - 150 : y + 90 };
      await run("tool:shape");
      if (await page.evaluate(() => !document.querySelector("#quick").hidden)) await run("tool:shape");
      await page.mouse.move(mark.x, mark.y);
      await page.mouse.down();
      await page.mouse.move(mark.x + 90, mark.y + 50, { steps: 3 });
      await page.mouse.up();
      if (await page.locator(".wb-write-dock").count()) await page.keyboard.press("Escape");
      await run("tool:select");
      await page.evaluate(() => { for (const motion of document.getAnimations()) motion.finish(); });
      await page.mouse.click(mark.x + 45, mark.y + 49);
      await page.waitForFunction(() => !document.querySelector("#context").hidden);
      await see(page, `${at}, selection`, "#context", bar);
      await openAll(page, "#context", `${at}, selection`, bar);
      await page.mouse.click(mark.x + 45, mark.y + 49, { button: "right" });
      const menu = await covers(page, "#options", bar);
      if (menu && menu !== "#context") faults.push(`${at}, secondary button: #options is over ${menu}`);
      await page.keyboard.press("Escape");
      await run("narrate");
      await see(page, `${at}, narration`, "#wb-narration", bar);
      await run("narrate");
      await run("confirmFinish");
      await see(page, `${at}, finish`, "dialog.wb-discard-popover", bar);
      await page.keyboard.press("Escape");
      await page.waitForFunction(() => !document.querySelector("dialog"));
      await run("clear");
      await page.evaluate(() => window.host.change({ selecting: true }));
      await see(page, `${at}, area`, ".wb-region-bar", bar);
      await page.evaluate(() => window.host.change({ selecting: false }));

      // What follows the bar while a panel is open.
      await run("tool:arrow");
      if (await page.evaluate(() => document.querySelector("#quick").hidden)) await run("tool:arrow");
      await page.locator("#quick [data-picker=swatches]").evaluate(node => node.click());
      const away = { ...bar, x: 100, y: size.height - y - 46 };
      await page.evaluate(next => window.host.change({ bar: next }), away);
      await see(page, `${at}, dragged`, "#quick", away);
      await see(page, `${at}, dragged`, "#options", away);
      await page.keyboard.press("Escape");
    }
    await page.close();
  }

  // On a board the main bar is on the same page, and the person moves it too.
  const page = await context.newPage();
  attachErrorGuards(page);
  page.setDefaultTimeout(5000);
  await page.setViewportSize({ width: 1040, height: 640 });
  await page.addInitScript(fakeHost, language);
  await page.goto(`${base}/whiteboard-board.html`);
  await page.locator(".wb-pill-title-btn", { hasText: "First" }).waitFor();
  for (const y of [90, 200, 330, 560]) {
    const grip = await page.locator("#tools .wb-grip").boundingBox();
    const tools = await page.locator("#tools").boundingBox();
    await page.mouse.move(grip.x + 5, grip.y + 10);
    await page.mouse.down();
    await page.mouse.move(grip.x + 5, y + grip.y - tools.y + 10, { steps: 3 });
    await page.mouse.up();
    for (const tool of ["eraser", "shape", "arrow", "text", "note", "laser"]) {
      await page.locator(`#tools [data-command="${tool}"]`).evaluate(node => node.click());
      await see(page, `board, bar at ${y}, ${tool}`, "#quick");
      await openAll(page, "#quick", `board, bar at ${y}, ${tool}`);
    }
    await page.locator('#tools [data-command="more"]').evaluate(node => node.click());
    await see(page, `board, bar at ${y}, more`, "#options");
    await page.keyboard.press("Escape");
  }
  await page.close();
  assert(!faults.length, `panels cover their own bars:\n${faults.join("\n")}`);
}

export async function checkBoards({ browser, ...tools }) {
  for (const [language, words] of Object.entries(WORDS)) {
    const context = await browser.newContext({ viewport: { width: 1040, height: 640 }, locale: language === "es" ? "es-ES" : "en-US" });
    await checkLibrary({ ...tools, context, words });
    await checkBoardWindow({ ...tools, context, words, language });
    await checkScreenBar({ ...tools, context, words, language });
    await checkHiddenPanel({ ...tools, context, words, language });
    await checkWaits({ ...tools, context, words, language });
    await checkPanelSides({ ...tools, context, language });
    await context.close();
  }
}
