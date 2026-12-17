// The sample device of the types, tags, and reorganization of Meetings. The app never reads this.
import type {
  MeetingEstimate, MeetingFolder, MeetingKind, MeetingOrganization, MeetingOrganizeOp, MeetingProposal, MeetingReorganizeStep, MeetingTag,
} from "../desktop-types";
import type { PreviewLibrary } from "../meeting-library-sample";
import { previewQuery } from "./base";

const base = (key: string, en: string, es: string, group?: string): MeetingKind => ({ key, en, es, base: true, ...(group ? { group } : {}) });
const baseKinds = (): MeetingKind[] => [
  base("daily", "Daily", "Daily", "rituals"), base("retro", "Retrospective", "Retrospectiva", "rituals"), base("refinement", "Refinement", "Refinamiento", "rituals"),
  base("planning", "Planning", "Planificación", "rituals"), base("review", "Review / demo", "Review / demo", "rituals"), base("one-to-one", "1:1", "1:1"),
  base("client", "Client", "Cliente"), base("interview", "Interview", "Entrevista"), base("other", "Other", "Otro"),
];

let kinds = baseKinds();
let suggestedKinds: MeetingKind[] = [{ key: "x-security-review", en: "Security review", es: "Revisión de seguridad" }];
/** Tags that the app made; the others are the person's. */
const system = new Set(["migración", "precios", "soporte"]);
let undo: { folders: MeetingFolder[]; meetings: Map<string, { folder: string | null; kind: string | null | undefined; tags: string[] }> } | undefined;

/** `?organization-read-only` shows the registry of a newer release: it reads, and every change is refused. */
const readOnly = previewQuery.has("organization-read-only");

const slug = (text: string) => text.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

export function organization(library: PreviewLibrary): MeetingOrganization {
  const counts = new Map<string, number>();
  for (const meeting of library.meetings) for (const tag of meeting.tags) counts.set(tag, (counts.get(tag) ?? 0) + 1);
  const tags: MeetingTag[] = [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([name, count]) => ({
    name, count, origin: system.has(name) ? "system" : "user", aliases: [],
  }));
  return { kinds: kinds.map(kind => ({ ...kind })), suggestedKinds: suggestedKinds.map(kind => ({ ...kind })), tags, canUndo: undo !== undefined, readOnly };
}

export function organize(library: PreviewLibrary, op: MeetingOrganizeOp): { key?: string | null } {
  if (readOnly) throw "meetingsOrganizationReadOnly";
  const rewrite = (change: (tags: string[]) => string[]) => {
    for (const meeting of library.meetings) meeting.tags = [...new Set(change(meeting.tags))];
  };
  switch (op.op) {
    case "addKind": {
      const name = op.name.trim();
      if (!name) throw "badRequest";
      const known = kinds.find(kind => [kind.en, kind.es].some(text => slug(text) === slug(name)));
      if (known) return { key: known.key };
      const key = `x-${slug(name)}`;
      kinds.push({ key, en: name, es: name });
      return { key };
    }
    case "renameKind": {
      const kind = kinds.find(known => known.key === op.key);
      if (!kind) throw "meetingNotFound";
      if (op.language === "es") kind.es = op.name.trim();
      else kind.en = op.name.trim();
      return { key: kind.key };
    }
    case "removeKind":
      kinds = kinds.filter(kind => kind.key !== op.key);
      for (const meeting of library.meetings) if (meeting.kind === op.key) meeting.kind = null;
      for (const folder of library.folders) if (folder.types?.includes(op.key)) folder.types = folder.types.filter(type => type !== op.key);
      return {};
    case "acceptKind": {
      const found = suggestedKinds.find(kind => kind.key === op.key);
      if (!found) throw "meetingNotFound";
      suggestedKinds = suggestedKinds.filter(kind => kind !== found);
      kinds.splice(kinds.length - 1, 0, found);
      return { key: found.key };
    }
    case "dismissKind":
      suggestedKinds = suggestedKinds.filter(kind => kind.key !== op.key);
      return {};
    case "renameTag":
      rewrite(tags => tags.map(tag => (tag === op.from ? op.to.trim() : tag)));
      system.delete(op.from);
      return {};
    case "mergeTags":
      rewrite(tags => tags.map(tag => (tag === op.from ? op.into : tag)));
      return {};
    case "removeTag":
      rewrite(tags => tags.filter(tag => tag !== op.name));
      return {};
    case "accept": {
      const meeting = library.meetings.find(known => known.id === op.id);
      const suggested = meeting?.suggested;
      if (!meeting || !suggested) throw "meetingNotFound";
      const done = { at: Math.floor(Date.now() / 1000), kind: null as string | null, tags: [] as string[], folder: null as string | null, created: [] as string[] };
      if ((op.part === "kind" || op.part === "all") && suggested.kind) {
        meeting.kind = suggested.kind;
        done.kind = suggested.kind;
        suggested.kind = null;
      }
      if (op.part === "tags" || op.part === "all") {
        meeting.tags = [...new Set([...meeting.tags, ...suggested.tags])];
        done.tags = suggested.tags;
        suggested.tags = [];
      }
      if ((op.part === "folder" || op.part === "all") && suggested.folder) {
        const pick = suggested.folder;
        let id = pick.id;
        if (!id) {
          let parent: string | null = null;
          for (const name of pick.path) {
            let folder = library.folders.find(known => known.name === name && known.parent === parent);
            if (!folder) {
              folder = { id: `f-${slug(name)}`, name, parent, auto: true, ...(name === pick.path[pick.path.length - 1] && pick.kind ? { types: [pick.kind] } : {}) };
              library.folders.push(folder);
              done.created.push(folder.id);
            }
            parent = folder.id;
          }
          id = parent;
        }
        meeting.folder = id;
        done.folder = id;
        suggested.folder = null;
      }
      if (!suggested.kind && suggested.tags.length === 0 && !suggested.folder) meeting.suggested = null;
      return {};
    }
    case "dismiss": {
      const meeting = library.meetings.find(known => known.id === op.id);
      if (!meeting) throw "meetingNotFound";
      meeting.suggested = null;
      return {};
    }
    case "undo": {
      const meeting = library.meetings.find(known => known.id === op.id);
      if (!meeting?.organized) throw "meetingNotFound";
      const done = meeting.organized;
      meeting.tags = meeting.tags.filter(tag => !done.tags.includes(tag));
      meeting.kind = null;
      meeting.folder = null;
      for (const id of done.created) library.folders = library.folders.filter(folder => folder.id !== id);
      meeting.organized = null;
      return {};
    }
  }
}

/** A sample of our base criteria (the app's own text lives in `organize::reorganize`). */
const ours = {
  en: "Keep what is already well organized, and change only what does not fit.\n- A recurring meeting (the same call, week after week) gets its own folder, named after the call.\n- The sprint rituals (dailies, retrospectives, refinements, plannings and reviews) go together in one folder, with a folder inside it for each ritual that has several meetings.\n- A meeting with no folder goes to the folder of its type, which is made even for a single meeting (not for the type Other).\n- Each client or project with at least two meetings gets its own folder, named after it.\n- One-to-ones go together, and interviews go together.\n- A meeting that fits no folder stays where it is.\n- Folder names are short and say what is inside.",
  es: "Mantener lo que ya está bien organizado y cambiar solo lo que no encaja.\n- Una reunión recurrente (la misma llamada, semana tras semana) tiene su propia carpeta, con el nombre de la llamada.\n- Los rituales del sprint (dailies, retrospectivas, refinamientos, planificaciones y reviews) van juntos en una carpeta, con una carpeta dentro para cada ritual que tenga varias reuniones.\n- Una reunión sin carpeta va a la carpeta de su tipo, que se crea aunque tenga una sola reunión (no para el tipo Otro).\n- Cada cliente o proyecto con al menos dos reuniones tiene su propia carpeta, con su nombre.\n- Las reuniones 1:1 van juntas, y las entrevistas también.\n- Una reunión que no encaja en ninguna carpeta se queda donde está.\n- Los nombres de las carpetas son cortos y dicen qué hay dentro.",
};

/** `?reorganize=organized` shows a library that is already organized: the proposal changes nothing. */
const organized = previewQuery.get("reorganize") === "organized";

/** The sample criteria are not read: the proposal is always the same, to show how it looks. */
export function reorganize(library: PreviewLibrary, step: MeetingReorganizeStep): MeetingEstimate | MeetingProposal | null {
  if (readOnly && step.step !== "estimate") throw "meetingsOrganizationReadOnly";
  switch (step.step) {
    case "estimate": {
      const loose = library.meetings.filter(meeting => !meeting.folder).length;
      const untyped = library.meetings.filter(meeting => !meeting.kind).length;
      return { meetings: library.meetings.length, calls: (loose > 0 ? 2 : 1) + untyped, quote: { engine: "copilot", model: "claude-sonnet-5.5", input: 3_100 + loose * 90, output: 900 + loose * 25, credits: 1.4 }, ours };
    }
    case "propose": {
      if (organized) return { folders: library.folders.map(folder => ({ ...folder })), moves: {}, merges: [], classified: {}, base: library.folders.map(folder => ({ ...folder })), leftOut: 0 };
      // One meeting with nothing (`?meetings=single`): it gets a type, tags and the folder of its type.
      if (library.meetings.length === 1 && library.folders.length === 0) {
        const [only] = library.meetings;
        return {
          folders: [{ id: "n-rituals", name: "Rituales sprint", parent: null }, { id: "n-dailies", name: "Dailies", parent: "n-rituals" }],
          moves: { [only.id]: "n-dailies" }, merges: [],
          classified: { [only.id]: { kind: "daily", tags: ["frenos", "gps", "estaciones"], title: "Daily del equipo de bicis" } },
          base: [], leftOut: 0,
        };
      }
      const find = (title: string) => library.meetings.find(meeting => meeting.title.startsWith(title))?.id;
      const folders: MeetingFolder[] = [
        ...library.folders.map(folder => ({ ...folder })),
        { id: "n-product", name: "Producto", parent: null },
        { id: "n-interviews", name: "Entrevistas", parent: "f-team" },
      ].filter(folder => folder.id !== "f-launch");
      const moves: Record<string, string | null> = {};
      for (const [title, folder] of [["Revisión del plan", "n-product"], ["Meet 2026", "n-product"], ["Entrevista", "n-interviews"]] as const) {
        const id = find(title);
        if (id) moves[id] = folder;
      }
      return { folders, moves, merges: [{ from: "q1", into: "producto" }], classified: {}, base: library.folders.map(folder => ({ ...folder })), leftOut: 0 };
    }
    case "apply": {
      undo = {
        folders: library.folders.map(folder => ({ ...folder })),
        meetings: new Map(library.meetings.map(meeting => [meeting.id, { folder: meeting.folder, kind: meeting.kind, tags: [...meeting.tags] }])),
      };
      library.folders = step.proposal.folders.map(folder => ({ ...folder }));
      for (const [id, folder] of Object.entries(step.proposal.moves)) {
        const meeting = library.meetings.find(known => known.id === id);
        if (meeting) meeting.folder = folder;
      }
      for (const merge of step.proposal.merges) for (const meeting of library.meetings) meeting.tags = [...new Set(meeting.tags.map(tag => (tag === merge.from ? merge.into : tag)))];
      for (const [id, given] of Object.entries(step.proposal.classified)) {
        const meeting = library.meetings.find(known => known.id === id);
        if (!meeting) continue;
        if (!meeting.kind && given.kind) meeting.kind = given.kind;
        meeting.tags = [...new Set([...meeting.tags, ...given.tags])];
        if (given.title && meeting.titleAuto) meeting.suggestedTitle = given.title;
      }
      return null;
    }
    case "undo": {
      if (!undo) throw "meetingNotFound";
      library.folders = undo.folders;
      for (const meeting of library.meetings) {
        const before = undo.meetings.get(meeting.id);
        if (before) Object.assign(meeting, { folder: before.folder, kind: before.kind, tags: before.tags });
      }
      undo = undefined;
      return null;
    }
  }
}
