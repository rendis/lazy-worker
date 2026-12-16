import { listen } from "@tauri-apps/api/event";
import type { FileListing, FileShare, FilesGranted, FilesMode, FilesScope, Transfer } from "../files";
import * as preview from "../preview";
import { native } from "../preview/base";
import { call } from "./call";

export const filesBridge = {
  /**
   * Lets a device that controls this one reach files here: the `folders` that the person chose (or the whole disk), read only or
   * with writing, for `minutes` from 1 to 1440 or until the person turns it off. A leading `~/` is the home folder.
   * Only the person at this device can do it, and only here.
   */
  async grantFiles(id: string, scope: FilesScope, folders: string[], mode: FilesMode, minutes: number | null): Promise<FilesGranted> {
    if (native) return call("grantFiles", { id, scope, folders, mode, minutes });
    return preview.files.grantFiles(id, scope, folders, mode, minutes);
  },
  /** Opens Privacy & Security at Full Disk Access. It changes nothing: the person turns the switch there. */
  async openFullDiskAccess(): Promise<void> {
    if (native) return call("openFullDiskAccess");
  },
  /** Ends the files that a device may reach, and the uploads it has in progress, now. */
  async revokeFiles(id: string): Promise<void> {
    if (native) return call("revokeFiles", { id });
    return preview.files.revokeFiles(id);
  },
  /** Opens the folder picker of this device and answers the path, or `null` when the person closed it. */
  async pickFolder(): Promise<string | null> {
    if (native) return call("pickFolder");
    return preview.files.pickFolder();
  },
  /** Opens the file picker of this device and answers the paths, or none when the person closed it. */
  async pickFiles(): Promise<string[]> {
    if (native) return call("pickFiles");
    return preview.files.pickFiles();
  },
  /** Opens the save window of this device, in Downloads, and answers the path, or `null` when the person closed it. */
  async pickSaveFile(name: string): Promise<string | null> {
    if (native) return call("pickSaveFile", { name });
    return preview.files.pickSaveFile(name);
  },
  /** What a device that this one controls shares with it. The device decides who may ask. */
  async remoteFileShare(id: string): Promise<FileShare> {
    if (native) return call("remoteCall", { id, request: { command: "getFileShare" } });
    return preview.files.remoteFileShare(id);
  },
  async remoteListFiles(id: string, root: string, path: string): Promise<FileListing> {
    if (native) return call("remoteCall", { id, request: { command: "listFiles", args: { root, path } } });
    return preview.files.remoteListFiles(id, root, path);
  },
  async remoteMakeFolder(id: string, root: string, path: string, name: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "makeFolder", args: { root, path, name } } });
    return preview.files.remoteMakeFolder(id, root, path, name);
  },
  async remoteDeleteEntry(id: string, root: string, path: string, recursive: boolean): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "deleteEntry", args: { root, path, recursive } } });
    return preview.files.remoteDeleteEntry(id, root, path, recursive);
  },
  /** Gives an entry of a shared folder a new name in its folder. It never replaces an entry. */
  async remoteRenameEntry(id: string, root: string, path: string, name: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "renameEntry", args: { root, path, name } } });
    return preview.files.remoteRenameEntry(id, root, path, name);
  },
  /** Saves a file of a shared folder in a private folder of this app and opens it with its default application. */
  async openRemoteFile(id: string, root: string, path: string): Promise<void> {
    if (native) return call("openRemoteFile", { id, root, path });
    return preview.files.openRemoteFile(id, root, path);
  },
  /** Queues files of this device to send into a folder of a shared folder of another device. */
  async queueUpload(id: string, root: string, path: string, files: string[]): Promise<void> {
    if (native) return call("queueUpload", { id, root, path, files });
    return preview.files.queueUpload(id, root, path, files);
  },
  /** Queues files of a shared folder to save here: one path to the file `destination`, several into the folder `destination`. */
  async queueDownload(id: string, root: string, paths: string[], destination: string): Promise<void> {
    if (native) return call("queueDownload", { id, root, paths, destination });
    return preview.files.queueDownload(id, root, paths);
  },
  async getTransfers(): Promise<Transfer[]> {
    if (native) return call("getTransfers");
    return preview.files.getTransfers();
  },
  async stopTransfer(id: number): Promise<void> {
    if (native) return call("stopTransfer", { id });
    return preview.files.stopTransfer(id);
  },
  async clearTransfers(): Promise<void> {
    if (native) return call("clearTransfers");
    return preview.files.clearTransfers();
  },
  /**
   * Calls `listener` when files are dragged over this window (`over`), leave it, or drop on it (`paths`). A preview has no
   * Finder, so it listens for a `lw-preview-drop` event on the window instead.
   */
  async onFileDrag(listener: (event: { kind: "over" } | { kind: "leave" } | { kind: "drop"; paths: string[] }) => void): Promise<void> {
    if (!native) {
      window.addEventListener("lw-preview-drop", event => listener({ kind: "drop", paths: (event as CustomEvent<string[]>).detail }));
      window.addEventListener("lw-preview-over", () => listener({ kind: "over" }));
      window.addEventListener("lw-preview-leave", () => listener({ kind: "leave" }));
      return;
    }
    await listen("tauri://drag-enter", () => listener({ kind: "over" }));
    await listen("tauri://drag-leave", () => listener({ kind: "leave" }));
    await listen<{ paths: string[] }>("tauri://drag-drop", event => listener({ kind: "drop", paths: event.payload.paths }));
  },
};
