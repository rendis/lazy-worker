import { type CaffeinateFlag, type CaffeinateSettings } from "../bridge/desktop";
import { mountDisclosure } from "../ui/dom";
import { mountRunFor } from "../ui/run-for";

const flags: CaffeinateFlag[] = ["i", "d", "m", "s", "u"];

export function mountCaffeinateForm() {
  const form = document.querySelector<HTMLFormElement>("#caffeinate-form")!;
  // The form listens to every edit, the ones of Run for too.
  const runFor = mountRunFor({
    host: form.querySelector<HTMLElement>("#caffeinate-run-for")!, id: "caffeinate", offers: ["untilStopped", "timer", "process"],
    onChange: () => {},
  });
  const preview = form.querySelector<HTMLElement>("#caffeinate-preview")!;
  const options = [...form.querySelectorAll<HTMLInputElement>("[data-caffeinate-option]")];
  const power = [...form.querySelectorAll<HTMLInputElement>('input[name="caffeinate-power"]')];
  const powerModes = form.querySelector<HTMLElement>(".caffeinate-power-modes")!;
  const flag = (name: CaffeinateFlag) => options.find(option => option.dataset.caffeinateOption === name)!;
  // One choice stands for three flags: `-s` works on the charger only, `-i` always, and `-d` also keeps the screen on.
  form.addEventListener("input", event => {
    const input = event.target as HTMLInputElement;
    if (input.name !== "caffeinate-power") return;
    flag("s").checked = input.value === "charger";
    flag("i").checked = input.value !== "charger";
    flag("d").checked = input.value === "screen";
    powerModes.dataset.selection = input.value;
  });
  // Advanced opens and closes while a session runs, so its switches can be read.
  const advanced = mountDisclosure(form.querySelector<HTMLButtonElement>("#caffeinate-advanced-toggle")!, form.querySelector<HTMLElement>("#caffeinate-advanced")!);
  const controls = [...form.querySelectorAll<HTMLInputElement | HTMLButtonElement>("input, button")]
    .filter(control => control !== advanced.trigger && !runFor.root.contains(control));
  let disabled = false;

  function read(): CaffeinateSettings {
    return {
      ...runFor.read() as Pick<CaffeinateSettings, "mode" | "seconds" | "pid">,
      flags: Object.fromEntries(options.map(option => [option.dataset.caffeinateOption, option.checked])) as CaffeinateSettings["flags"],
    };
  }

  function render(): void {
    const settings = read();
    runFor.setDisabled(disabled);
    for (const control of controls) control.disabled = disabled;
    const selected = flags.filter(flag => settings.flags[flag]).map(flag => "-" + flag);
    const command = ["/usr/bin/caffeinate", ...selected];
    if (settings.mode === "timer") command.push("-t", Number.isFinite(settings.seconds) ? String(settings.seconds) : "<seconds>");
    if (settings.mode === "process") command.push("-w", settings.pid ? String(settings.pid) : "<pid>");
    preview.textContent = command.join(" ");
  }

  function set(settings: CaffeinateSettings): void {
    runFor.set(settings);
    for (const option of options) option.checked = settings.flags[option.dataset.caffeinateOption as CaffeinateFlag];
    // Saved settings with neither flag, or with both, keep the device awake always; the screen flag also keeps it awake on battery.
    const screen = flag("d").checked;
    const charger = flag("s").checked && !flag("i").checked && !screen;
    const shown = screen ? "screen" : charger ? "charger" : "always";
    if (!charger) flag("i").checked = true;
    for (const input of power) input.checked = input.value === shown;
    powerModes.dataset.selection = shown;
    render();
  }

  function settingsForSave(previous: CaffeinateSettings): CaffeinateSettings {
    const settings = read();
    if (!Object.values(settings.flags).some(Boolean)) throw "caffeinateNoFlags";
    return { ...settings, ...runFor.forSave(previous) as Pick<CaffeinateSettings, "mode" | "seconds" | "pid"> };
  }

  form.addEventListener("input", render);
  form.addEventListener("submit", event => event.preventDefault());
  return {
    form,
    set,
    /** Takes how long it runs from the setup guide, and saves it as an edit of the form does. */
    setRun(run: Pick<CaffeinateSettings, "mode" | "seconds" | "pid">): void {
      runFor.set({ ...read(), ...run });
      render();
      form.dispatchEvent(new Event("input"));
    },
    settingsForSave,
    onChange(listener: () => void): void {
      form.addEventListener("input", listener);
    },
    setDisabled(value: boolean): void {
      if (disabled === value) return;
      disabled = value;
      render();
    },
  };
}
