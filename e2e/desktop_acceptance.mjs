import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { Builder, By, Capabilities, until } from "selenium-webdriver";

const root = process.cwd();
const application = path.resolve(root, "src-tauri/target/debug/ai-video-studio");
const project = process.env.AVS_E2E_PROJECT;
const media = process.env.AVS_E2E_MEDIA;
const backup = process.env.AVS_E2E_BACKUP;
const restored = process.env.AVS_E2E_RESTORED;
const artifacts = process.env.AVS_E2E_ARTIFACTS || "artifacts";
fs.mkdirSync(artifacts, { recursive: true });

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let driver;

async function installDialogBridge() {
  await driver.executeScript(
    `const internals = window.__TAURI_INTERNALS__;
     if (!internals || typeof internals.invoke !== "function") {
       throw new Error("Tauri invoke bridge is unavailable in the desktop webview");
     }
     const originalInvoke = internals.invoke.bind(internals);
     const savePaths = [arguments[0], arguments[2], arguments[3]];
     const openPaths = [arguments[1], arguments[0], arguments[2]];
     window.__AVS_E2E_DIALOG_CALLS = [];
     internals.invoke = async (command, args, options) => {
       window.__AVS_E2E_DIALOG_CALLS.push(command);
       if (command === "plugin:dialog|save") {
         const selected = savePaths.shift();
         if (!selected) throw new Error("Unexpected extra native save-dialog request");
         return selected;
       }
       if (command === "plugin:dialog|open") {
         const selected = openPaths.shift();
         if (!selected) throw new Error("Unexpected extra native open-dialog request");
         return args?.options?.multiple ? [selected] : selected;
       }
       return originalInvoke(command, args, options);
     };
     window.__AVS_E2E_DIALOG_BRIDGE = true;`,
    project, media, backup, restored,
  );
  const installed = await driver.executeScript("return window.__AVS_E2E_DIALOG_BRIDGE === true");
  assert.equal(installed, true, "test file-picker bridge was not installed");
}

async function click(selector) {
  console.log("CLICK:", selector);
  const element = await driver.findElement(By.css(selector));
  await driver.executeScript("arguments[0].scrollIntoView({block: 'center', inline: 'center'})", element);
  const point = await driver.executeScript(
    "const r = arguments[0].getBoundingClientRect(); return {x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2), disabled: !!arguments[0].disabled};",
    element,
  );
  assert.equal(point.disabled, false, `Cannot click disabled control: ${selector}`);
  const found = spawnSync("xdotool", ["search", "--onlyvisible", "--name", "AI Video Studio"], { encoding: "utf8" });
  if (found.status !== 0 || !found.stdout.trim()) throw new Error("Could not locate the AI Video Studio X11 window");
  const windowId = found.stdout.trim().split("\n").at(-1);
  const geometry = spawnSync("xdotool", ["getwindowgeometry", "--shell", windowId], { encoding: "utf8" });
  if (geometry.status !== 0) throw new Error("Could not read the editor window geometry");
  const originX = Number(geometry.stdout.match(/^X=(\\d+)/m)?.[1] || 0);
  const originY = Number(geometry.stdout.match(/^Y=(\\d+)/m)?.[1] || 0);
  const focus = spawnSync("xdotool", ["windowfocus", "--sync", windowId], { stdio: "inherit" });
  if (focus.status !== 0) throw new Error("Could not focus the AI Video Studio window");
  const move = spawnSync("xdotool", ["mousemove", "--sync", String(originX + point.x), String(originY + point.y)], { stdio: "inherit" });
  if (move.status !== 0) throw new Error("Could not move the X11 pointer");
  const pressed = spawnSync("xdotool", ["click", "1"], { stdio: "inherit" });
  if (pressed.status !== 0) throw new Error("Could not click the X11 pointer");
  await sleep(300);
}

async function setValue(selector, value) {
  const element = await driver.findElement(By.css(selector));
  await driver.executeScript(
    `const el = arguments[0];
     const value = arguments[1];
     const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
     setter.call(el, value);
     el.dispatchEvent(new Event("input", { bubbles: true }));
     el.dispatchEvent(new Event("change", { bubbles: true }));
     el.blur();`,
    element,
    String(value),
  );
}

async function waitText(selector, expected) {
  console.log("WAIT:", selector, expected);
  await driver.wait(async () => {
    try {
      return (await driver.findElement(By.css(selector)).getText()).includes(expected);
    } catch {
      return false;
    }
  }, 20000, `Timed out waiting for ${selector} to contain "${expected}"`);
}

async function main() {
  assert.ok(fs.existsSync(application), `Tauri binary missing: ${application}`);
  assert.ok(fs.existsSync(media), `Media fixture missing: ${media}`);

  const driverLog = fs.createWriteStream(path.join(artifacts, "tauri-driver.log"));
  const tauriDriver = spawn(
    "tauri-driver",
    ["--port", "4444", "--native-port", "4445"],
    { env: { ...process.env, RUST_LOG: "tauri_driver=debug" }, stdio: ["ignore", "pipe", "pipe"] },
  );
  tauriDriver.stdout.pipe(driverLog);
  tauriDriver.stderr.pipe(driverLog);

  try {
    // Do not probe the raw TCP socket: tauri-driver proxies connections to
    // WebKitWebDriver. Selenium's first HTTP request creates the session.
    await sleep(2000);
    const capabilities = new Capabilities();
    capabilities.set("tauri:options", { application });
    capabilities.setBrowserName("wry");
    driver = await new Builder()
      .withCapabilities(capabilities)
      .usingServer("http://127.0.0.1:4444/")
      .build();

    const heading = "header .project-heading h1";
    console.log("STEP: WebDriver session ready; waiting for editor heading");
    await driver.wait(async (d) => {
      try {
        return (await d.findElement(By.css(heading)).getText()) === "No project open";
      } catch {
        return false;
      }
    }, 20000, "Editor heading did not load");
    // Only native file-picker responses are stubbed. All project, media and edit
    // commands still execute through the real Tauri Rust IPC and SQLite store.
    console.log("STEP: install dialog bridge");
    await installDialogBridge();

    // Create a real .avs project through the visible New button.
    console.log("STEP: create project");
    await click("header .top-actions button:nth-of-type(1)");
    await waitText(heading, "avs-gui-e2e");

    // Import fixture media through the visible Import button.
    console.log("STEP: import media");
    await click("header .top-actions button:nth-of-type(3)");
    await waitText(".asset-row", "acceptance-fixture.mp4");

    // Add a track/clip and trim from the Inspector.
    console.log("STEP: add clip");
    await click('button[title="Add to timeline"]');
    const clip = 'button[title*="drag to move"]';
    await driver.wait(until.elementLocated(By.css(clip)), 20000);
    await click(clip);
    await setValue("#source-in-frame", 10);
    await setValue("#source-out-frame", 100);
    console.log("STEP: trim clip or rename track");
    await click(".inspector-content button.primary-wide");
    await waitText(clip, "90f");

    // Exercise Rust-backed undo and redo.
    console.log("STEP: undo redo");
    await click('button[aria-label="Undo (Ctrl+Z)"]');
    await click('button[aria-label="Redo (Ctrl+Shift+Z)"]');

    // Add and rename a second track.
    console.log("STEP: add track");
    await click(".timeline-actions button:last-of-type");
    await driver.wait(async () => (await driver.findElements(By.css(".track-name-button"))).length === 2, 20000);
    await click(".track-name-button:nth-of-type(2)");
    await setValue("#track-name", "Audio Guide");
    await click(".inspector-content button.primary-wide");
    await waitText(".track-name-button:nth-of-type(2)", "Audio Guide");

    // AI Board open/close and timeline zoom controls.
    await click("header .top-actions button:last-of-type");
    await waitText(".ai-panel h3", "AI planning is not connected yet");
    await click('.ai-panel button[aria-label="Close AI panel"]');
    await click('button[aria-label="Zoom timeline out"]');
    await waitText(".zoom-readout", "35s");
    await click('button[aria-label="Zoom timeline in"]');
    await waitText(".zoom-readout", "30s");

    // Save and create a validated backup through the isolated file-picker response bridge.
    console.log("STEP: save project");
    await click("header .top-actions button:nth-of-type(5)");
    console.log("STEP: create backup");
    await click("header .top-actions button:nth-of-type(6)");
    await waitText(".statusbar", "Validated backup created");

    // Close and reopen the original SQLite-backed .avs project.
    console.log("STEP: close project");
    await click("header .top-actions button:nth-of-type(4)");
    console.log("STEP: reopen project");
    await click("header .top-actions button:nth-of-type(2)");
    await waitText(heading, "avs-gui-e2e");
    await waitText(".track-name-button:nth-of-type(2)", "Audio Guide");

    // Restore the validated backup to a separate destination.
    await click("header .top-actions button:nth-of-type(4)");
    console.log("STEP: restore backup");
    await click("header .top-actions button:nth-of-type(7)");
    await waitText(heading, "avs-gui-e2e");
    await waitText(".track-name-button:nth-of-type(2)", "Audio Guide");

    console.log("PASS: interactive Tauri UI create/import/trim/history/track/save/reopen/backup/restore (file-picker bridge stubbed).");
  } catch (error) {
    console.error("GUI ACCEPTANCE FAILURE:", error?.stack || error);
    if (driver) {
      try {
        console.error("DIALOG BRIDGE:", await driver.executeScript("return window.__AVS_E2E_DIALOG_BRIDGE"));
        console.error("DIALOG CALLS:", await driver.executeScript("return window.__AVS_E2E_DIALOG_CALLS"));
        console.error("PROJECT HEADING:", await driver.executeScript("return document.querySelector('header .project-heading h1')?.textContent"));
        console.error("VISIBLE BUTTONS:", await driver.executeScript("return Array.from(document.querySelectorAll('header .top-actions button')).map(b => b.textContent.trim())"));
      } catch (diagnosticError) {
        console.error("GUI diagnostics unavailable:", diagnosticError?.message || diagnosticError);
      }
      try {
        const screenshot = await driver.takeScreenshot();
        fs.writeFileSync(path.join(artifacts, "desktop-acceptance-failure.png"), screenshot, "base64");
      } catch {}
    }
    throw error;
  } finally {
    if (driver) {
      try { await driver.quit(); } catch {}
    }
    tauriDriver.kill("SIGTERM");
    await sleep(300);
    driverLog.end();
  }
}

await main();
