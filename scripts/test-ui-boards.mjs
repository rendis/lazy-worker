// The Boards checks of `npm run test:ui`: the library in the panel, and the board window over a fake host, so what the
// host says (a deleted board, a new title, a state) reaches the page in the order the test chooses.

const WORDS = {
  en: { newBoard: "New board", rename: "Rename", moveTo: "Move to…", remove: "Delete", favorites: "Favorites", star: "Add to favorites", noFavorites: "No favorite boards yet", discard: "Discard", controls: "Screen annotation controls" },
  es: { newBoard: "Nueva pizarra", rename: "Cambiar nombre", moveTo: "Mover a…", remove: "Eliminar", favorites: "Favoritas", star: "Añadir a favoritas", noFavorites: "Aún no hay pizarras favoritas", discard: "Descartar", controls: "Controles de anotación en pantalla" },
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
function fakeHost(language) {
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

export async function checkBoards({ browser, ...tools }) {
  for (const [language, words] of Object.entries(WORDS)) {
    const context = await browser.newContext({ viewport: { width: 1040, height: 640 }, locale: language === "es" ? "es-ES" : "en-US" });
    await checkLibrary({ ...tools, context, words });
    await checkBoardWindow({ ...tools, context, words, language });
    const controls = await context.newPage();
    await controls.goto(`${tools.base}/whiteboard-controls.html`);
    await controls.getByRole("toolbar", { name: words.controls }).waitFor({ timeout: 5000 });
    await context.close();
  }
}
