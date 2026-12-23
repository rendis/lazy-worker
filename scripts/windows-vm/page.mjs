// Drives a page of the app in the test machine, over the debugging port that `vm.sh app` opens. `vm.sh page` calls it:
//   page.mjs <port> <shot.png|-> [javascript...]
// Each script runs in order as the body of an async function, with `$(selector)`, `wait(ms)` and `click(words or selector)`.
// PAGE=<part of the title or address> picks another page than the first one; LIST=1 names them all.
import fs from "node:fs";

const [port, shot, ...scripts] = process.argv.slice(2);
const pages = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).filter(page => page.type === "page");
if (process.env.LIST) for (const page of pages) console.log(page.title, page.url);
const want = process.env.PAGE;
const page = want ? pages.find(page => page.url.includes(want) || page.title.includes(want)) : pages.find(page => new URL(page.url).pathname === "/") ?? pages[0];
if (!page) throw new Error("The app shows no such page.");

const socket = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((open, fail) => { socket.onopen = open; socket.onerror = () => fail(new Error("The page did not answer.")); });
let last = 0;
const waiting = new Map();
socket.onmessage = event => {
  const message = JSON.parse(event.data);
  waiting.get(message.id)?.(message.result);
  waiting.delete(message.id);
};
const send = (method, params = {}) => new Promise(answer => {
  waiting.set(++last, answer);
  socket.send(JSON.stringify({ id: last, method, params }));
});

const helpers = `const $ = selector => document.querySelector(selector);
  const wait = ms => new Promise(done => setTimeout(done, ms));
  const click = what => {
    const named = [...document.querySelectorAll("button, a, [role=tab], [role=button], label")].find(item => item.textContent.trim() === what && item.offsetParent);
    const target = named ?? $(what);
    if (!target) throw new Error("nothing to click: " + what);
    target.click();
  };`;
for (const script of scripts) {
  const { result, exceptionDetails } = await send("Runtime.evaluate", { expression: `(async () => { ${helpers}\n${script}\n})()`, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) {
    console.error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    process.exitCode = 1;
    break;
  }
  if (result.value !== undefined) console.log(typeof result.value === "string" ? result.value : JSON.stringify(result.value));
}
if (shot !== "-") fs.writeFileSync(shot, Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
socket.close();
