import assert from "node:assert/strict";
import { test } from "node:test";
import { isLinkError, isRefusal, refusal, type Session } from "./remote.ts";

const perms = (overrides: Partial<Session["permissions"]> = {}): Session["permissions"] => ({
  control: false,
  applications: false,
  actions: false,
  screen: false,
  ...overrides,
});

test("local-only requests and safety-sensitive toggles refuse as localOnly", () => {
  assert.equal(refusal("grantShell", undefined, perms({ capabilities: ["tools", "awake", "actions"] })), "localOnly");
  assert.equal(refusal("startMeetingRecording", undefined, perms({ capabilities: ["meetings"] })), "localOnly");
  assert.equal(refusal("useApplication", undefined, perms({ capabilities: ["useApplications"] })), "localOnly");
  assert.equal(refusal("setMirrorAutoClose", { mode: "after30m" }, perms({ capabilities: ["useApplications"] })), "localOnly");

  // Meetings detection and Quick start arming stay local-only; disabling Quick start is allowed with tools.
  assert.equal(refusal("setToolActive", { tool: "meetings", active: true }, perms({ capabilities: ["tools", "awake"] })), "localOnly");
  assert.equal(refusal("setQuickStart", { tool: "meetings", include: true }, perms({ capabilities: ["tools"] })), "localOnly");
  assert.equal(refusal("setQuickStart", { tool: "meetings", include: false }, perms({ capabilities: ["tools"] })), undefined);

  // Turning on login launch, closed-lid awake, or start-on-launch is local-only; turning them off is permitted.
  assert.equal(refusal("setLoginLaunch", { enabled: true }, perms({ capabilities: ["tools"] })), "localOnly");
  assert.equal(refusal("setLoginLaunch", { enabled: false }, perms({ capabilities: ["tools"] })), undefined);
  assert.equal(refusal("setLidMode", { mode: "charger" }, perms({ capabilities: ["awake"] })), "localOnly");
  assert.equal(refusal("setLidMode", { mode: "sleep" }, perms({ capabilities: ["awake"] })), undefined);
  assert.equal(refusal("setStartToolsOnLaunch", { enabled: true }, perms({ capabilities: ["tools"] })), "localOnly");
  assert.equal(refusal("setStartToolsOnLaunch", { enabled: false }, perms({ capabilities: ["tools"] })), undefined);
});

test("capability list enforces per-module permissions and screen access", () => {
  const onlyAwake = perms({ capabilities: ["awake"] });
  assert.equal(refusal("setToolActive", { tool: "caffeinate" }, onlyAwake), undefined);
  assert.equal(refusal("setToolActive", { tool: "proxy" }, onlyAwake), "notPermitted");
  assert.equal(refusal("setProviderActive", undefined, onlyAwake), "notPermitted");
  assert.equal(refusal("listMeetings", undefined, onlyAwake), "notPermitted");
  assert.equal(refusal("getScreenSharing", undefined, onlyAwake), "notPermitted");

  const withScreenAndProxy = perms({ screen: true, capabilities: ["passThrough", "providers", "meetings"] });
  assert.equal(refusal("setToolActive", { tool: "proxy" }, withScreenAndProxy), undefined);
  assert.equal(refusal("setProviderActive", undefined, withScreenAndProxy), undefined);
  assert.equal(refusal("listMeetings", undefined, withScreenAndProxy), undefined);
  assert.equal(refusal("getScreenSharing", undefined, withScreenAndProxy), undefined);
});

test("legacy peers without capabilities list map switches accurately", () => {
  const legacyControl = perms({ control: true, applications: false, actions: false, screen: false });
  assert.equal(refusal("setToolActive", { tool: "proxy" }, legacyControl), undefined);
  assert.equal(refusal("setProviderActive", undefined, legacyControl), undefined);
  assert.equal(refusal("listApplications", undefined, legacyControl), "notPermitted");
  assert.equal(refusal("listActions", undefined, legacyControl), "notPermitted");

  const legacyApps = perms({ control: false, applications: true, actions: true });
  assert.equal(refusal("listApplications", undefined, legacyApps), undefined);
  assert.equal(refusal("listActions", undefined, legacyApps), undefined);
  assert.equal(refusal("setToolActive", { tool: "caffeinate" }, legacyApps), "notPermitted");
});

test("classifies link errors and calm refusals", () => {
  assert.equal(isLinkError("sshDenied"), true);
  assert.equal(isLinkError("sshRefused"), true);
  assert.equal(isLinkError("localOnly"), false);
  assert.equal(isLinkError(null), false);

  assert.equal(isRefusal("localOnly"), true);
  assert.equal(isRefusal("notPermitted"), true);
  assert.equal(isRefusal("sshDenied"), false);
});
