/**
 * How long a tool runs: the Run for row and the controls of the chosen option under it. Each tool states which options
 * it offers. Timer takes a duration, Process a running program of this device (its list is Local-only), and Schedule
 * shows the content the tool gives for it. The fields of the chosen option crossfade, and their area glides to its height.
 */
import { desktop, type RunFor, type RunMode, type RunningProcess } from "../bridge/desktop";
import { h, icon } from "./dom";
import { segments, settingRow, textField } from "./ui";
import type { Message } from "../i18n/messages";
import { setHidden } from "./motion";

const options: Record<RunMode, { icon: string; text: Message }> = {
  untilStopped: { icon: "infinity", text: "untilStopped" },
  timer: { icon: "timer", text: "runForTimer" },
  process: { icon: "cpu", text: "runForProcess" },
  schedule: { icon: "calendar-clock", text: "runForSchedule" },
};

export type RunForControl = ReturnType<typeof mountRunFor>;

/**
 * Builds the control inside `host`. `id` names its elements (`<id>-run-…`). `schedule` is the content of the Schedule
 * option, for a tool that offers it. `onChange` follows every edit of the person. Build it before the page translates
 * and draws its icons, because its words are `data-text` and its icons `data-lucide`.
 */
export function mountRunFor({ host, id, offers, schedule, label: text = "runFor", onChange }: {
  host: HTMLElement;
  id: string;
  offers: readonly RunMode[];
  schedule?: HTMLElement;
  /** The name of the row, when the tool is not named around it. */
  label?: Message;
  onChange: () => void;
}) {
  const label = h("span", { class: "setting-label", id: `${id}-run-label`, "data-text": text });
  const modes = segments({
    name: "run", radio: `${id}-run`, icons: true, class: "run-for-modes", labelledBy: label.id,
    choices: offers.map(mode => ({
      value: mode, icon: options[mode].icon, label: h("span", { "data-text": options[mode].text }), input: { id: `${id}-run-mode-${mode}` },
    })),
  });
  modes.dataset.selection = offers[0];
  const inputs = [...modes.querySelectorAll("input")];

  const duration = (textField({ class: "run-for-duration", attributes: { id: `${id}-run-duration`, type: "number", min: "1", step: "1", inputmode: "numeric", disabled: true } }) as HTMLInputElement);
  const unit = h("select", { id: `${id}-run-unit`, "data-label": "runForUnit", "aria-label": "Unit", disabled: true },
    h("option", { value: "minutes", "data-text": "runForMinutes" }), h("option", { value: "seconds", "data-text": "runForSeconds" }));
  const timerField = settingRow({
    icon: "hourglass", label: h("label", { for: duration.id, "data-text": "runForDuration" }), class: "run-for-field",
    attributes: { "data-run-field": "timer", "aria-hidden": "true" },
    control: h("div", { class: "run-for-timer" }, duration, h("div", { class: "run-for-unit" }, unit, icon("chevron-right"))),
  });

  const search = (textField({ attributes: { id: `${id}-run-process`, type: "text", role: "combobox", "aria-autocomplete": "list", "aria-expanded": "false", "aria-controls": `${id}-run-processes`, autocomplete: "off", spellcheck: "false", placeholder: " ", disabled: true } }) as HTMLInputElement);
  const feedback = (status: string, text: Message) => h("span", { "data-process-status": status, "data-text": text, hidden: true });
  const processFeedback = [
    feedback("loading", "runForLoadingProcesses"), feedback("error", "runForListProcessesFailed"),
    feedback("local", "runForProcessesLocalOnly"), feedback("empty", "runForNoProcesses"),
  ];
  const refresh = h("button", { type: "button", "data-text": "runForRefreshProcesses", disabled: true });
  const processLabel = h("label", { id: `${id}-run-process-label`, for: search.id, "data-text": "runForRunningProcess" });
  const list = h("ul", { class: "run-for-process-list", id: `${id}-run-processes`, role: "listbox", "aria-labelledby": processLabel.id });
  const popup = h("div", { class: "popover run-for-process-popup", "aria-hidden": "true" },
    h("div", { class: "run-for-process-toolbar" }, h("p", { role: "status", class: "run-for-process-feedback" }, ...processFeedback), refresh),
    list);
  const picker = h("div", { class: "run-for-process-picker" },
    h("div", { class: "run-for-process-control" }, search,
      h("span", { class: "run-for-process-placeholder", "aria-hidden": "true", "data-text": "runForChooseProcess" }), icon("chevron-right")),
    popup);
  const pid = (textField({ class: "run-for-pid", attributes: { id: `${id}-run-pid`, type: "number", min: "1", max: "2147483647", step: "1", inputmode: "numeric", placeholder: "PID", "data-label": "runForPid", "aria-label": "Manual PID", disabled: true } }) as HTMLInputElement);
  const processField = settingRow({
    icon: "search", label: processLabel, class: "run-for-field", attributes: { "data-run-field": "process", "aria-hidden": "true" },
    control: h("div", { class: "run-for-process-entry" }, picker, pid),
  });

  const scheduleField = schedule && h("div", { class: "run-for-field", "data-run-field": "schedule", "aria-hidden": "true" }, schedule);
  const groups = [
    offers.includes("timer") && timerField, offers.includes("process") && processField, offers.includes("schedule") && scheduleField,
  ].filter((group): group is HTMLDivElement => Boolean(group));
  const fields = h("div", { class: "run-for-fields" }, ...groups);
  const root = h("div", { class: "run-for" }, settingRow({ icon: "clock", label, control: modes }), fields);
  host.append(root);

  const main = host.closest("main") ?? document.documentElement;
  const controls = [...inputs, duration, unit, search, refresh, pid];
  let disabled = false;
  let activeFields: HTMLElement | undefined;
  let processes: RunningProcess[] = [];
  let processesRequested = false;
  let loading = false;
  let loadFailed = false;
  /** The device refused the list: only the person there sees its programs. */
  let localOnly = false;
  let pickerOpen = false;
  let query = "";
  let activeOption: HTMLElement | null = null;

  function read(): RunFor {
    return {
      mode: (inputs.find(input => input.checked)?.value ?? offers[0]) as RunMode,
      seconds: duration.valueAsNumber * (unit.value === "minutes" ? 60 : 1),
      pid: pid.value === "" ? null : pid.valueAsNumber,
    };
  }

  /** The area under the row takes the height of the chosen option, so the rows under it glide. */
  function fitFields(): void {
    const height = activeFields?.offsetHeight ?? 0;
    if (height || !activeFields) fields.style.height = `${height}px`;
  }

  function positionPicker(): void {
    if (!pickerOpen || !activeFields) return;
    const viewport = window.visualViewport;
    const viewportTop = viewport?.offsetTop ?? 0;
    const viewportBottom = viewportTop + (viewport?.height ?? window.innerHeight);
    const mainTop = Math.max(main.getBoundingClientRect().top, viewportTop);
    const anchor = activeFields.getBoundingClientRect();
    const below = viewportBottom - anchor.bottom;
    const above = anchor.top - mainTop;
    const openAbove = below < 135 && above > below;
    popup.toggleAttribute("data-above", openAbove);
    popup.style.maxHeight = `${Math.max(44, (openAbove ? above : below) - 9)}px`;
  }

  const resize = new ResizeObserver(() => {
    fitFields();
    positionPicker();
  });
  groups.forEach(group => resize.observe(group));

  function showSavedProcess(): void {
    search.value = processes.find(process => process.pid === pid.valueAsNumber)?.name ?? "";
  }

  function highlightProcess(option: HTMLElement | null): void {
    activeOption?.setAttribute("aria-selected", "false");
    activeOption = option;
    if (!option) {
      search.removeAttribute("aria-activedescendant");
      return;
    }
    option.setAttribute("aria-selected", "true");
    search.setAttribute("aria-activedescendant", option.id);
    const top = option.offsetTop;
    const bottom = top + option.offsetHeight;
    if (top < list.scrollTop) list.scrollTop = top;
    if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight;
  }

  function renderProcessList(): void {
    if (!pickerOpen) {
      showSavedProcess();
      return;
    }
    const filter = query.trim().toLowerCase();
    const matches = processes.filter(process => process.name.toLowerCase().includes(filter) || String(process.pid).includes(filter));
    const highlightedPid = activeOption?.dataset.pid;
    const entries = matches.map(process => {
      const name = h("span", { title: process.name }, process.name);
      return h("li", { id: `${id}-run-process-${process.pid}`, "data-pid": String(process.pid), role: "option", "aria-selected": "false" },
        name, h("span", {}, `PID ${process.pid}`));
    });
    list.replaceChildren(...entries);
    highlightProcess(entries.find(option => option.dataset.pid === highlightedPid) ?? null);
    const status = loading ? "loading" : localOnly ? "local" : loadFailed ? "error" : matches.length === 0 ? "empty" : "";
    for (const message of processFeedback) setHidden(message, message.dataset.processStatus !== status);
  }

  async function loadProcesses(): Promise<void> {
    if (loading) return;
    processesRequested = true;
    loading = true;
    list.setAttribute("aria-busy", "true");
    refresh.setAttribute("aria-disabled", "true");
    renderProcessList();
    try {
      processes = await desktop.listProcesses();
      loadFailed = false;
      localOnly = false;
    } catch (error) {
      loadFailed = true;
      localOnly = error === "localOnly";
    } finally {
      loading = false;
      list.removeAttribute("aria-busy");
      refresh.removeAttribute("aria-disabled");
      renderProcessList();
    }
  }

  function setPickerOpen(open: boolean): void {
    pickerOpen = open;
    refresh.disabled = !open;
    popup.toggleAttribute("data-open", open);
    popup.setAttribute("aria-hidden", String(!open));
    search.setAttribute("aria-expanded", String(open));
  }

  function openPicker(filter: string): void {
    if (pickerOpen) return;
    query = filter;
    setPickerOpen(true);
    positionPicker();
    if (loading) renderProcessList();
    else void loadProcesses();
  }

  function closePicker(): void {
    if (!pickerOpen) return;
    setPickerOpen(false);
    highlightProcess(null);
    showSavedProcess();
  }

  function chooseProcess(option: HTMLElement | null): void {
    const selectedPid = option?.dataset.pid;
    if (!selectedPid) return;
    const changed = pid.value !== selectedPid;
    pid.value = selectedPid;
    closePicker();
    if (changed) pid.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function render(): void {
    const run = read();
    const nextFields = groups.find(group => group.dataset.runField === run.mode);
    modes.dataset.selection = run.mode;
    if (nextFields !== activeFields) {
      activeFields = nextFields;
      for (const group of groups) {
        const active = group === activeFields;
        group.toggleAttribute("data-active", active);
        group.setAttribute("aria-hidden", String(!active));
        group.inert = !active;
      }
      fitFields();
    }
    if (disabled || run.mode !== "process") closePicker();
    else if (!processesRequested) void loadProcesses();
    if (!pickerOpen) showSavedProcess();
    for (const control of controls) {
      control.disabled = disabled || (control === refresh && !pickerOpen) || control.closest("[data-run-field]:not([data-active])") !== null;
    }
  }

  window.addEventListener("resize", positionPicker);
  window.addEventListener("scroll", positionPicker, { passive: true });
  main.addEventListener("scroll", positionPicker, { passive: true });
  window.visualViewport?.addEventListener("resize", positionPicker);
  window.visualViewport?.addEventListener("scroll", positionPicker);
  search.addEventListener("focus", () => search.select());
  search.addEventListener("click", () => {
    if (pickerOpen) return;
    openPicker("");
    search.select();
  });
  search.addEventListener("input", event => {
    // Typing a search changes no setting.
    event.stopPropagation();
    if (!pickerOpen) openPicker(search.value);
    else {
      query = search.value;
      highlightProcess(null);
      renderProcessList();
      list.scrollTop = 0;
    }
  });
  search.addEventListener("keydown", event => {
    if (event.isComposing) return;
    if (event.key === "Enter") {
      event.preventDefault();
      if (!pickerOpen) openPicker("");
      else chooseProcess(activeOption ?? (list.children.length === 1 ? list.querySelector("li") : null));
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    if (!pickerOpen) openPicker("");
    const entries = [...list.querySelectorAll("li")];
    const current = entries.findIndex(entry => entry === activeOption);
    const target = event.key === "ArrowDown" ? Math.min(current + 1, entries.length - 1)
      : current === -1 ? entries.length - 1 : Math.max(current - 1, 0);
    highlightProcess(entries[target] ?? null);
  });
  picker.addEventListener("keydown", event => {
    if (event.key !== "Escape" || event.isComposing || !pickerOpen) return;
    event.preventDefault();
    search.focus();
    closePicker();
    search.select();
  });
  picker.addEventListener("focusout", event => {
    if (!(event.relatedTarget instanceof Node) || !picker.contains(event.relatedTarget)) closePicker();
  });
  document.addEventListener("pointerdown", event => {
    if (event.target instanceof Node && !picker.contains(event.target)) closePicker();
  });
  list.addEventListener("mousedown", event => {
    if (event.target instanceof HTMLElement && event.target.closest("li")) event.preventDefault();
  });
  list.addEventListener("click", event => {
    if (event.target instanceof HTMLElement) chooseProcess(event.target.closest("li"));
  });
  refresh.addEventListener("mousedown", event => event.preventDefault());
  refresh.addEventListener("click", () => { void loadProcesses(); });
  for (const control of [...inputs, duration, unit, pid]) {
    control.addEventListener("input", () => {
      render();
      onChange();
    });
  }

  render();

  return {
    root,
    read,
    /** Shows a saved choice. A mode this tool does not offer shows its first option. */
    set(run: RunFor): void {
      const mode = offers.includes(run.mode) ? run.mode : offers[0];
      for (const input of inputs) input.checked = input.value === mode;
      const useMinutes = run.seconds % 60 === 0;
      duration.value = String(useMinutes ? run.seconds / 60 : run.seconds);
      unit.value = useMinutes ? "minutes" : "seconds";
      pid.value = run.pid === null ? "" : String(run.pid);
      render();
    },
    /** The choice to save. An incomplete field of the chosen option throws its message; another option's keeps `previous`. */
    forSave(previous: RunFor): RunFor {
      const run = read();
      const validDuration = Number.isInteger(run.seconds) && run.seconds > 0 && run.seconds <= 4_294_967_295;
      const validPid = run.pid !== null && Number.isInteger(run.pid) && run.pid > 0 && run.pid <= 2_147_483_647;
      if (run.mode === "timer" && !validDuration) throw "runForInvalidDuration";
      if (run.mode === "process" && !validPid) throw "runForInvalidPid";
      if (!validDuration) run.seconds = previous.seconds;
      if (!validPid) run.pid = null;
      return run;
    },
    setDisabled(value: boolean): void {
      if (disabled === value) return;
      disabled = value;
      render();
    },
  };
}

/** True when an error only says that a field of Run for is not filled in yet. */
export function incompleteRunFor(error: unknown): boolean {
  return error === "runForInvalidPid" || error === "runForInvalidDuration";
}
