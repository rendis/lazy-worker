// What every sample shares: the address query that selects a sample state, and the version of the app.
import { isTauri } from "@tauri-apps/api/core";
import { version as previewVersion } from "../../../src-tauri/tauri.conf.json";

export { previewVersion };
/** True in the app, false in a browser preview. */
export const native = isTauri();
/** The address query. A preview picks a sample state with it, such as `?remote=studio` or `?meetings=empty`. */
export const previewQuery = new URLSearchParams(location.search);
/** `?session-offset=<seconds>` makes every running time of a preview that much longer, to check long times. */
export const previewSessionOffset = Number(previewQuery.get("session-offset")) || 0;
