#!/usr/bin/env node
// The speech benchmark of Meetings (dev only; nothing here ships). It runs the real speech helper on the same audio under
// different decoder and chunker settings and prints the word error rate overall and on short words, greetings and names.
// The test is `speech_bench` (src-tauri/src/meetings/transcribe/speech_bench.rs); this script prepares its input.
//
//   npm run test:speech                         the synthetic Spanish call (say voices), every configuration
//   npm run test:speech -- --dir <folder>       your own audio: name.wav + name.txt (or name.you.wav / name.others.wav)
//   npm run test:speech -- --configs A,O,R+F    only these (A live final chunks now: 10-28 s, beam 5; O 1.0.0-beta.43
//                                               chunks and greedy; R end-of-meeting pass; B longer chunks, C previous
//                                               text, D beam 5, H greedy, K beam 3, E language per stretch, F names,
//                                               G Cohere Nano, P Parakeet, W Whisper; "best" combines)
//   npm run test:speech -- --names "Hugo Luis,Jimmy,Petra"
//   npm run test:speech -- --lang es            one language instead of Spanish/English (default auto)
//   npm run speech:synth                        only makes the synthetic call
//   npm run speech:clean                        deletes the synthetic call and every kept recording (see below)
//
// A real call: start a dev build with LW_KEEP_SPEECH_AUDIO=1 (never in a release), record, and the audio of each channel is
// kept in `speech-audio/` of the app's folder. Make the reference by correcting the transcript export of that meeting
// into <id>.txt beside the wavs, then `npm run test:speech -- --dir <that folder> --names "..."`.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const cache = path.join(os.homedir(), ".cache/lazy-worker-poc/speech");
const synthetic = path.join(cache, "synthetic");
/** The folders of the dev builds where `LW_KEEP_SPEECH_AUDIO=1` keeps the audio of a recording. */
const kept = ["com.rendis.lazyworker.preview", "com.rendis.lazyworker.dev", "com.rendis.lazyworker"].map(id => path.join(os.homedir(), "Library/Application Support", id, "speech-audio"));

const argv = process.argv.slice(2);
const command = ["synth", "clean"].includes(argv[0]) ? argv.shift() : "bench";
const flag = name => { const at = argv.indexOf(`--${name}`); return at >= 0 ? argv[at + 1] : undefined; };

// Two short Spanish calls: greetings, short words, names and English terms, three voices with pauses between turns.
const EDDY = "Eddy (Spanish (Mexico))";
const CALLS = {
  "call-es": [
    ["Paulina", "Hola, buenos días a todos. Gracias por conectarse."],
    [EDDY, "Buenos días. Hola Petra, hola Jimmy."],
    ["Mónica", "Hola Hugo Luis, qué tal. Sí, ya estamos todos."],
    ["Paulina", "Perfecto. Eh, empezamos con el sprint review. Jimmy, puedes compartir pantalla?"],
    [EDDY, "Sí. Ya. Un segundo, ok."],
    [EDDY, "Listo. Hoy cerramos el pull request del dashboard y el deploy a staging."],
    ["Mónica", "No, el deploy falló ayer. Hay un bug en el pipeline de CI."],
    ["Paulina", "Ok. Petra, puedes revisar el backlog después de la reunión?"],
    ["Mónica", "Sí, claro. Yo me encargo. Gracias, Hugo Luis."],
    [EDDY, "De nada. Entonces el viernes hacemos el release. Hasta luego."],
    ["Paulina", "Gracias a todos. Hasta luego, nos vemos."],
  ],
  "call-es-2": [
    ["Mónica", "Buenas tardes a todos. Hola Petra, hola Jimmy, qué gusto verlos."],
    [EDDY, "Hola Mónica. Buenas. Eh, perdón, estaba en mute."],
    ["Paulina", "No pasa nada. Hugo Luis, ya puedes empezar con el demo."],
    [EDDY, "Sí, claro. Ok, voy a abrir el staging. Ya cargó."],
    ["Mónica", "Ah ok, ya lo veo. Y el login con Google, sí funciona?"],
    [EDDY, "No, todavía no. Es un bug del token. Jimmy lo está arreglando."],
    ["Paulina", "Ya. Entonces el feedback de los usuarios lo vemos el lunes. Petra, tú tienes los números?"],
    ["Mónica", "Sí, los tengo en el dashboard. Te los mando por Slack."],
    ["Paulina", "Perfecto, gracias. Buenas noches a todos, nos vemos mañana. Chao."],
  ],
};
const NAMES = "Hugo Luis,Jimmy,Petra";

/** The samples (16-bit mono, 16 kHz) of a wav that `say` wrote. */
function readWav(file) {
  const bytes = fs.readFileSync(file);
  let at = 12;
  while (at + 8 <= bytes.length) {
    const id = bytes.toString("ascii", at, at + 4);
    const size = bytes.readUInt32LE(at + 4);
    if (id === "data") return new Int16Array(bytes.buffer.slice(bytes.byteOffset + at + 8, bytes.byteOffset + at + 8 + size));
    at += 8 + size + (size % 2);
  }
  throw new Error(`no data in ${file}`);
}

function writeWav(file, samples) {
  const header = Buffer.alloc(44);
  header.write("RIFF", 0); header.writeUInt32LE(36 + samples.length * 2, 4); header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16); header.writeUInt16LE(1, 20); header.writeUInt16LE(1, 22);
  header.writeUInt32LE(16000, 24); header.writeUInt32LE(32000, 28); header.writeUInt16LE(2, 32); header.writeUInt16LE(16, 34);
  header.write("data", 36); header.writeUInt32LE(samples.length * 2, 40);
  fs.writeFileSync(file, Buffer.concat([header, Buffer.from(samples.buffer, samples.byteOffset, samples.byteLength)]));
}

function synth() {
  fs.mkdirSync(synthetic, { recursive: true });
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "lw-say-"));
  for (const [name, script] of Object.entries(CALLS)) {
    const parts = [];
    script.forEach(([voice, text], at) => {
      const out = path.join(temp, `${name}-${at}.wav`);
      const made = spawnSync("say", ["-v", voice, "-o", out, "--file-format=WAVE", "--data-format=LEI16@16000", text]);
      if (made.status !== 0) throw new Error(`say failed for ${voice}: ${made.stderr}`);
      parts.push(readWav(out));
      // A pause between turns of 0.8 to 1.6 s, as people leave in a call.
      parts.push(new Int16Array(Math.round((0.8 + ((at * 37) % 9) / 10) * 16000)));
    });
    const all = new Int16Array(parts.reduce((total, part) => total + part.length, 0) + 16000);
    let at = 16000;
    for (const part of parts) { all.set(part, at); at += part.length; }
    writeWav(path.join(synthetic, `${name}.wav`), all);
    fs.writeFileSync(path.join(synthetic, `${name}.txt`), `${script.map(([, text]) => text).join("\n")}\n`);
    console.log(`synthetic call ${name} (voices of the system, not people): ${(all.length / 16000).toFixed(0)} s`);
  }
  fs.rmSync(temp, { recursive: true, force: true });
}

function clean() {
  for (const folder of [synthetic, ...kept]) {
    if (fs.existsSync(folder)) { fs.rmSync(folder, { recursive: true, force: true }); console.log(`deleted ${folder}`); }
  }
}

if (command === "clean") {
  clean();
} else if (command === "synth") {
  synth();
} else {
  const custom = flag("dir");
  const dir = custom ? path.resolve(custom) : synthetic;
  if (!custom) synth();
  const env = {
    ...process.env,
    LW_SPEECH_DIR: dir,
    LW_SPEECH_NAMES: flag("names") ?? (custom ? "" : NAMES),
    ...(flag("configs") ? { LW_SPEECH_CONFIGS: flag("configs") } : {}),
    ...(flag("lang") ? { LW_SPEECH_LANG: flag("lang") } : {}),
  };
  const run = spawnSync("cargo", ["test", "--manifest-path", "src-tauri/Cargo.toml", "speech_bench::the_speech_benchmark", "--", "--ignored", "--nocapture", "--test-threads=1"], { cwd: root, env, stdio: "inherit" });
  process.exit(run.status ?? 1);
}
