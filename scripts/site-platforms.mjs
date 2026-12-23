// The section of the landing page that says what works on each system, from the same list as Help and docs/platforms.md
// (src/help/platforms.ts). Both languages are in the page, and the style shows the one of the reader.
import { topics } from "../src/help/articles.ts";
import { cells, efforts, features, missing, onDevice, platforms, shared, waitBetween, waitOf, waits } from "../src/help/platforms.ts";
import { messages } from "../src/i18n/messages.ts";

const escape = text => text.replace(/[&<>"]/g, sign => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[sign]);
const both = (en, es) => (en === es ? escape(en) : `<span data-lang="en" lang="en">${escape(en)}</span><span data-lang="es" lang="es">${escape(es)}</span>`);
const say = key => both(messages.en[key], messages.es[key]);

const signs = {
  yes: '<path d="m5 12.5 4.5 4.5L19 7.5"/>',
  part: '<circle cx="12" cy="12" r="8.5"/><path d="M12 3.5a8.5 8.5 0 0 1 0 17z" fill="currentColor" stroke="none"/>',
  todo: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
  no: '<path d="M7 12h10"/>',
};
const svg = (content, size = 16) => `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${content}</svg>`;
const mark = state => `<span class="fit-mark" data-state="${state}">${svg(signs[state])}<span class="sr-only">${say(cells[state].label)}</span></span>`;
/** What a pending part waits for: its work as one, two or three bars, or the connection, and its words. */
const effort = wait => `<span class="effort" data-effort="${wait}">${wait === "link" ? svg('<path d="M9 17H7A5 5 0 0 1 7 7h2M15 7h2a5 5 0 1 1 0 10h-2M8 12h8"/>', 14) : '<span aria-hidden="true"><i></i><i></i><i></i></span>'}${say(waits[wait])}</span>`;
/** What the note says while the two cannot meet: how much one change brings. */
function apartNote() {
  const opens = shared.filter(feature => !feature.pending).length;
  const words = lang => messages[lang][efforts[missing.link.effort]].toLowerCase();
  return [`Not connected yet: one change of ${words("en")} opens ${opens} of these ${shared.length}`,
    `Aún no se conectan: un solo cambio de ${words("es")} abre ${opens} de estas ${shared.length}`];
}
const logos = {
  macos: '<path d="M18.71 19.5c-.83 1.24-1.71 2.45-3.05 2.47-1.34.03-1.77-.79-3.29-.79-1.53 0-2 .77-3.27.82-1.31.05-2.3-1.32-3.14-2.53C4.25 17 2.94 12.45 4.7 9.39c.87-1.52 2.43-2.48 4.12-2.51 1.28-.02 2.5.87 3.29.87.78 0 2.26-1.07 3.81-.91.65.03 2.47.26 3.64 1.98-.09.06-2.17 1.28-2.15 3.81.03 3.02 2.65 4.03 2.68 4.04-.03.07-.42 1.44-1.38 2.83M15.96 6.33c.67-.81 1.12-1.94 1-3.08-.96.04-2.13.64-2.82 1.45-.61.7-1.15 1.85-.99 2.96 1.07.08 2.15-.52 2.81-1.33"/>',
  windows: '<path d="M3 3h8.5v8.5H3zM12.5 3H21v8.5h-8.5zM3 12.5h8.5V21H3zM12.5 12.5H21V21h-8.5z"/>',
  linux: '<circle cx="12" cy="12" r="6" fill="none" stroke="currentColor" stroke-width="2"/><circle cx="4.6" cy="12" r="1.9"/><circle cx="15.7" cy="5.6" r="1.9"/><circle cx="15.7" cy="18.4" r="1.9"/>',
};
const logo = id => `<svg class="os" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">${logos[id]}</svg>`;
/** The logo of a system, with its name for a screen reader and for the pointer. */
const system = ({ id, label }) => `<span class="os-name" title="${label}">${logo(id)}<span class="sr-only">${label}</span></span>`;

/** One side of the pair: a laptop with the logo of its system on the screen, and the three systems to choose from. */
function side(name, label, chosen) {
  return `<fieldset class="pair-side" data-side="${name}">
            <legend>${label}</legend>
            <div class="pc" aria-hidden="true">
              <div class="pc-lid"><div class="pc-screen">${platforms.map(({ id }) => `<span class="pc-os" data-system="${id}">${logo(id)}</span>`).join("")}</div></div>
              <div class="pc-base"></div>
            </div>
            <div class="pair-choices"><span class="pair-thumb" aria-hidden="true"></span>${platforms.map(({ id, label: named }) =>
              `<label title="${named}"><input type="radio" name="pair-${name}" value="${id}"${id === chosen ? " checked" : ""}>${logo(id)}<span class="sr-only">${named}</span></label>`).join("")}</div>
          </fieldset>`;
}

/** The link between both: light that travels to the one that is controlled, and a ring with a mark for each feature that works. */
function link(ready) {
  const step = 360 / shared.length;
  const marks = shared.map((_, index) => `<path d="M42 5a37 37 0 0 1 ${(37 * Math.sin((step - 9) * Math.PI / 180)).toFixed(2)} ${(37 - 37 * Math.cos((step - 9) * Math.PI / 180)).toFixed(2)}" transform="rotate(${(index * step + 4.5).toFixed(1)} 42 42)" style="--n:${index}"${index < ready ? " data-on" : ""}/>`).join("");
  return `<div class="pair-link" aria-hidden="true">
            <div class="beam"><i></i><i></i><i></i></div>
            <div class="ring"><svg viewBox="0 0 84 84">${marks}</svg><strong>${ready}</strong></div>
          </div>`;
}

export function platformsSection() {
  const [from, to] = ["macos", "linux"];
  const ready = shared.filter(feature => onDevice(feature, from, to) === "yes").length;
  const states = feature => Object.fromEntries(platforms.flatMap(a => platforms.map(b => [`${a.id}-${b.id}`, onDevice(feature, a.id, b.id)])));
  const tiles = shared.map((feature, index) => {
    const all = states(feature);
    const work = Object.fromEntries(platforms.flatMap(a => platforms.map(b => [`${a.id}-${b.id}`, waitBetween(feature, a.id, b.id)])));
    return `<li class="pair-item" style="--n:${index}" data-state="${all[`${from}-${to}`]}" data-pairs="${escape(JSON.stringify(all))}" data-work="${escape(JSON.stringify(work))}">
              <span class="swap">${Object.keys(cells).map(state => mark(state)).join("")}</span><span>${say(feature.name)}</span><span class="swap">${[...Object.keys(efforts), "link"].map(wait => effort(wait)).join("")}</span></li>`;
  }).join("\n            ");
  const groups = topics.map(topic => ({ topic, own: features.filter(feature => feature.topic === topic.id) })).filter(({ own }) => own.length).map(({ topic, own }, index) => `<details class="fit-group" name="fit"${index === 1 ? " open" : ""}>
            <summary><span class="fit-name">${say(topic.title)}</span>${platforms.map(platform =>
              `<span class="fit-count">${system(platform)}<span>${own.filter(feature => feature[platform.id] === "yes").length}/${own.length}</span></span>`).join("")}</summary>
            <table class="fit-table">
              <thead><tr><th scope="col">${say("platformFeature")}</th>${platforms.map(platform => `<th scope="col">${system(platform)}</th>`).join("")}</tr></thead>
              <tbody>${own.map(feature => `
                <tr><th scope="row">${say(feature.name)}${feature.note ? `<small>${say(feature.note)}</small>` : ""}</th>${platforms.map(({ id }) => `<td>${mark(feature[id])}${feature[id] === "todo" ? `<small>${say(waits[waitOf(feature)])}</small>` : ""}</td>`).join("")}</tr>`).join("")}
              </tbody>
            </table>
          </details>`).join("\n          ");
  return `<section class="section" id="systems">
      <div class="container">
        <div class="section-head">
          <h2>${both("Mac, Windows and Ubuntu, together.", "Mac, Windows y Ubuntu, juntos.")}</h2>
          <p class="section-sub">${both("One device controls and the other is controlled. Choose both and see what they do together today.",
            "Un dispositivo controla y el otro es controlado. Elige los dos y mira qué hacen juntos hoy.")}</p>
        </div>
        <div class="pair" id="pair" data-note="${escape(JSON.stringify(apartNote()))}">
          <div class="pair-stage">
          ${side("from", both("Controls", "Controla"), from)}
          ${link(ready)}
          ${side("to", both("Is controlled", "Es controlado"), to)}
          </div>
          <p class="pair-note" role="status"><span class="pair-count">${both(`${ready} of ${shared.length} available today`, `${ready} de ${shared.length} disponibles hoy`)}</span></p>
          <ul class="pair-list">
            ${tiles}
          </ul>
        </div>
        <h3 class="fit-title">${both("Every feature, system by system", "Todas las funciones, sistema por sistema")}</h3>
        <ul class="fit-legend">${Object.keys(cells).map(state => `<li><span class="fit-mark" data-state="${state}">${svg(signs[state])}</span>${say(cells[state].label)}</li>`).join("")}</ul>
        <div class="fit-groups">
          ${groups}
        </div>
        <h3 class="fit-title">${say("platformPendingTitle")}</h3>
        <p class="section-sub">${say("platformPendingText")}</p>
        <ul class="todo-list">
          ${Object.values(missing).map(({ name, takes, effort: level }) => `<li><strong>${say(name)}</strong>${effort(level)}<p>${say(takes)}</p></li>`).join("\n          ")}
        </ul>
      </div>
    </section>`;
}
