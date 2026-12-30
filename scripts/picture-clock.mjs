// The moment and the version that every picture of the app shows, for the README, the site and Help. The samples count their
// days and minutes from now, so without this a picture taken again would differ with nothing changed in the app.
export const timezoneId = "America/New_York";
const MOMENT = new Date("2026-12-15T10:30:00-05:00");
const VERSION = "1.0.0";

/** Stops the clock of the pages of a context at the moment. Their timers go on, so what moves still ends. */
export async function stopClock(context) {
  await context.clock.setFixedTime(MOMENT);
  await context.addInitScript(([version, moment]) => {
    // The empty page that a tab opens with has no storage.
    if (location.origin !== "null") localStorage.setItem("lazy-worker-preview-version", version);
    // The samples count how long a tool has been on with this one, so a slow machine would show another second.
    Object.defineProperty(performance, "now", { value: () => Date.now() - moment });
  }, [VERSION, MOMENT.getTime()]);
}

/** Moves the stopped clock of a page `ms` past the moment, for a scene that waits for something to happen. */
export const clockAt = (page, ms) => page.clock.setFixedTime(new Date(MOMENT.getTime() + ms));

/** Lets the timers of a page go `ms` ahead at once, without waiting for them. What they start still draws, and an animation still takes its time. */
export async function passTime(page, ms) {
  await page.clock.runFor(ms);
  await page.evaluate(() => new Promise(resolve => setTimeout(resolve, 0)));
}

/** Opens `url` at the moment and lets `seconds` of the page's own time go by, for a sample that plays. */
export async function playFor(page, url, seconds) {
  await page.clock.install({ time: MOMENT });
  await page.goto(url);
  await page.clock.pauseAt(new Date(MOMENT.getTime() + 5_000));
  // The page draws and answers its own calls between two steps.
  for (let step = 0; step < seconds * 4; step += 1) {
    await page.clock.runFor(250);
    await page.waitForTimeout(20);
  }
}
