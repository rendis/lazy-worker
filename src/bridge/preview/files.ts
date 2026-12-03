// The sample files that a device shares, and the checks that a request for them makes.
import {
  type FileListing, type FileShare, type FilesGranted, type FilesMode, type FilesScope, type PrivacyCheck, type Transfer, previewAddFile,
  previewClearTransfers, previewDelete, previewFileSize, previewList, previewMakeFolder, previewQueue, previewRename, previewShareRoots,
  previewStopTransfer, previewTransfers,
} from "../files";
import { previewQuery } from "./base";
import { previewControllerList, previewDevices, previewLogList } from "./devices";
import { previewGate } from "./gate";

/**
 * What each controlled sample device shares with this one. `?files-off`, `?files-ro` (read only), `?files-home` (the home folder), and `?files-disk` (the whole disk)
 * change what `studio` shares. Only that device can change it, so a preview never does.
 */
function previewShareOf(id: string): FileShare {
  if (id !== "studio" || previewQuery.has("files-off")) return { on: false };
  const scope: FilesScope = previewQuery.has("files-disk") ? "disk" : previewQuery.has("files-home") ? "home" : "folders";
  return {
    on: true, scope, mode: previewQuery.has("files-ro") ? "read" : "readWrite",
    until: previewQuery.has("files-forever") ? "untilOff" : Math.floor(Date.now() / 1000) + 2 * 3600,
    roots: previewShareRoots(scope),
  };
}
/** A sample device that has not shared files answers a file request as the real one does. */
function previewFilesGate(id: string, write: boolean): FileShare & { on: true } {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  previewGate("listFiles");
  const share = previewShareOf(id);
  if (!share.on || (write && share.mode !== "readWrite")) throw "notPermitted";
  return share;
}
/**
 * What the app reads when a grant is saved, so macOS asks its questions then. A preview waits as macOS would, and answers with a closed
 * Downloads and an iCloud Drive that no one answered. `?privacy-none` has nothing protected, and `?privacy-ok` has every place open.
 */
async function previewPrivacy(scope: FilesScope, folders: string[]): Promise<PrivacyCheck[]> {
  if (previewQuery.has("privacy-none")) return [];
  await new Promise(resolve => setTimeout(resolve, 1400));
  const all = previewQuery.has("privacy-ok");
  const home: PrivacyCheck[] = [
    { path: "~/Desktop", touch: "readable" }, { path: "~/Documents", touch: "readable" },
    { path: "~/Downloads", touch: all ? "readable" : "denied" }, { path: "~/Library/Mobile Documents", touch: all ? "readable" : "pending" },
  ];
  if (scope === "home") return home;
  if (scope === "disk") return [...home, { path: "/Volumes/Backup", touch: "readable" }];
  return folders.map(path => ({ path, touch: "readable" as const }));
}

export async function grantFiles(id: string, scope: FilesScope, folders: string[], mode: FilesMode, minutes: number | null): Promise<FilesGranted> {
  const controller = previewControllerList().find(item => item.id === id);
  if (!controller) throw "notPaired";
  if (minutes !== null && (!Number.isInteger(minutes) || minutes < 1 || minutes > 1440)) throw "shellDurationInvalid";
  if (scope === "folders" && (folders.length === 0 || folders.length > 16)) throw "filesFolderInvalid";
  controller.files = {
    scope, folders: scope === "disk" ? [] : scope === "home" ? ["~"] : [...folders], mode,
    until: minutes === null ? "untilOff" : Math.floor(Date.now() / 1000) + minutes * 60,
  };
  previewLogList().unshift({
    time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "filesGranted", outcome: "ok",
    detail: `${scope} ${mode}`,
  });
  return { ...controller.files, privacy: await previewPrivacy(scope, folders) };
}

export async function revokeFiles(id: string): Promise<void> {
  const controller = previewControllerList().find(item => item.id === id);
  if (!controller) throw "notPaired";
  controller.files = null;
  previewLogList().unshift({
    time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "filesRevoked", outcome: "ok",
  });
}

export async function pickFolder(): Promise<string | null> {
  return "/Users/alex/Documents/Proyectos";
}

export async function pickFiles(): Promise<string[]> {
  return ["/Users/alex/Desktop/informe.pdf", "/Users/alex/Desktop/foto.jpg"];
}

export async function pickSaveFile(name: string): Promise<string | null> {
  return `/Users/alex/Downloads/${name}`;
}

export async function remoteFileShare(id: string): Promise<FileShare> {
  previewGate("getFileShare");
  return previewShareOf(id);
}

export async function remoteListFiles(id: string, root: string, path: string): Promise<FileListing> {
  previewFilesGate(id, false);
  await new Promise(resolve => setTimeout(resolve, 250));
  return previewList(root, path);
}

export async function remoteMakeFolder(id: string, root: string, path: string, name: string): Promise<void> {
  previewFilesGate(id, true);
  previewMakeFolder(root, path, name);
}

export async function remoteDeleteEntry(id: string, root: string, path: string, recursive: boolean): Promise<void> {
  previewFilesGate(id, true);
  previewDelete(root, path, recursive);
}

export async function remoteRenameEntry(id: string, root: string, path: string, name: string): Promise<void> {
  previewFilesGate(id, true);
  previewRename(root, path, name);
}

export async function openRemoteFile(id: string, root: string, path: string): Promise<void> {
  previewFilesGate(id, false);
  previewQueue("download", id, path.split("/").pop() ?? path, previewFileSize(root, path), () => {}, true);
}

export async function queueUpload(id: string, root: string, path: string, files: string[]): Promise<void> {
  previewFilesGate(id, true);
  for (const file of files) {
    const name = file.split("/").pop() ?? file;
    const size = name.endsWith(".pdf") ? 8_000_000 : 2_400_000;
    previewQueue("upload", id, name, size, () => previewAddFile(root, path, name, size));
  }
}

export async function queueDownload(id: string, root: string, paths: string[]): Promise<void> {
  previewFilesGate(id, false);
  for (const path of paths) previewQueue("download", id, path.split("/").pop() ?? path, previewFileSize(root, path), () => {});
}

export async function getTransfers(): Promise<Transfer[]> {
  return previewTransfers();
}

export async function stopTransfer(id: number): Promise<void> {
  previewStopTransfer(id);
}

export async function clearTransfers(): Promise<void> {
  previewClearTransfers();
}
