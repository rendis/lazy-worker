// The section of the landing page that says what works on each system, from the same list as Help and docs/platforms.md
// (src/help/platforms.ts). Both languages are in the page, and the style shows the one of the reader.
import { topics } from "../src/help/articles.ts";
import { cells, effortBetween, efforts, features, missing, onDevice, platforms, shared, works } from "../src/help/platforms.ts";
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
/** How much work a pending part is: one, two or three bars, and its words. */
const effort = level => `<span class="effort" data-effort="${level}"><span aria-hidden="true"><i></i><i></i><i></i></span>${say(efforts[level])}</span>`;
const laptop = '<rect x="4.5" y="5" width="15" height="10.5" rx="1.5"/><path d="M2.5 19h19"/>';
const monitor = '<rect x="3" y="4" width="18" height="12" rx="1.5"/><path d="M12 16v4M8.5 20h7"/>';
const drawings = { macos: laptop, windows: monitor, linux: laptop };

/** One side of the pair: its drawing and the three systems to choose from. */
function side(name, label, chosen) {
  return `<fieldset class="pair-side" data-side="${name}">
            <legend>${label}</legend>
            ${platforms.map(({ id }) => `<span class="pair-device" data-system="${id}"${id === chosen ? "" : " hidden"}>${svg(drawings[id], 88)}</span>`).join("")}
            <div class="pair-choices">${platforms.map(({ id, label: system }) =>
              `<label><input type="radio" name="pair-${name}" value="${id}"${id === chosen ? " checked" : ""}><span>${system}</span></label>`).join("")}</div>
          </fieldset>`;
}

export function platformsSection() {
  const [from, to] = ["macos", "linux"];
  const states = feature => Object.fromEntries(platforms.flatMap(a => platforms.map(b => [`${a.id}-${b.id}`, onDevice(feature, a.id, b.id)])));
  const tiles = shared.map(feature => {
    const all = states(feature);
    const work = Object.fromEntries(platforms.flatMap(a => platforms.map(b => [`${a.id}-${b.id}`, effortBetween(feature, a.id, b.id)])));
    return `<li class="pair-item" data-state="${all[`${from}-${to}`]}" data-pairs="${escape(JSON.stringify(all))}" data-work="${escape(JSON.stringify(work))}">
              ${Object.keys(cells).map(state => mark(state)).join("")}<span>${say(feature.name)}</span>${Object.keys(efforts).map(level => effort(level)).join("")}</li>`;
  }).join("\n            ");
  const groups = topics.map(topic => ({ topic, own: features.filter(feature => feature.topic === topic.id) })).filter(({ own }) => own.length).map(({ topic, own }, index) => `<details class="fit-group"${index === 1 ? " open" : ""}>
            <summary><span class="fit-name">${say(topic.title)}</span>${platforms.map(({ id, label }) =>
              `<span class="fit-count"><span>${label}</span> ${own.filter(feature => works(feature[id])).length}/${own.length}</span>`).join("")}</summary>
            <table class="fit-table">
              <thead><tr><th scope="col">${say("platformFeature")}</th>${platforms.map(({ label }) => `<th scope="col">${label}</th>`).join("")}</tr></thead>
              <tbody>${own.map(feature => `
                <tr><th scope="row">${say(feature.name)}${feature.note ? `<small>${say(feature.note)}</small>` : ""}</th>${platforms.map(({ id }) => `<td>${mark(feature[id])}${feature[id] === "todo" ? `<small>${say(efforts[missing[feature.pending].effort])}</small>` : ""}</td>`).join("")}</tr>`).join("")}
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
        <div class="pair" id="pair">
          <div class="pair-stage">
          ${side("from", both("Controls", "Controla"), from)}
          <div class="pair-link" aria-hidden="true"><span></span></div>
          ${side("to", both("Is controlled", "Es controlado"), to)}
          </div>
          <p class="pair-note" role="status"><span class="pair-count">${both(`${shared.filter(feature => onDevice(feature, from, to) === "yes").length} of ${shared.length} available today`,
            `${shared.filter(feature => onDevice(feature, from, to) === "yes").length} de ${shared.length} disponibles hoy`)}</span></p>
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
