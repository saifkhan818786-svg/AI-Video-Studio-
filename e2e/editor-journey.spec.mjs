import assert from "node:assert/strict";

const projectPath = process.env.AVS_E2E_PROJECT;
const mediaPath = process.env.AVS_E2E_MEDIA;
const backupPath = process.env.AVS_E2E_BACKUP;
const restoredPath = process.env.AVS_E2E_RESTORED;

describe("AI Video Studio interactive desktop acceptance", () => {
  let saveDialog;
  let openDialog;

  before(async () => {
    assert.ok(projectPath && mediaPath && backupPath && restoredPath, "CI fixture paths must be configured");
    saveDialog = await browser.tauri.mock("plugin:dialog|save");
    openDialog = await browser.tauri.mock("plugin:dialog|open");
    await saveDialog.mockReturnValue(projectPath);
    await openDialog.mockReturnValue([mediaPath]);
    await browser.pause(500);
  });

  it("creates, edits, saves, reopens and restores a real .avs project through the desktop UI", async () => {
    const projectHeading = await $("header .project-heading h1");
    await expect(projectHeading).toHaveText("No project open");

    // New project and native file-picker bridge.
    await $("header .top-actions button:nth-of-type(1)").click();
    await expect(projectHeading).toHaveText("avs-gui-e2e");

    // Import a real fixture file through the app's native dialog plugin.
    await $("header .top-actions button:nth-of-type(3)").click();
    const assetRow = await $(".asset-row");
    await assetRow.waitForDisplayed();
    assert.match(await assetRow.getText(), /acceptance-fixture\.mp4/);

    // Create a track and clip through visible editor controls.
    await $('button[title="Add to timeline"]').click();
    const clip = await $('button[title*="drag to move"]');
    await clip.waitForDisplayed();
    await clip.click();

    // Trim from the Inspector and verify the timeline reflects the new duration.
    await $("#source-in-frame").setValue("10");
    await $("#source-out-frame").setValue("100");
    await $('.inspector-content button.primary-wide').click();
    assert.match(await (await $('button[title*="drag to move"]')).getText(), /90f/);

    // Exercise history controls against the Rust-backed project journal.
    const undo = await $('button[aria-label="Undo (Ctrl+Z)"]');
    const redo = await $('button[aria-label="Redo (Ctrl+Shift+Z)"]');
    await undo.click();
    await redo.click();

    // Add and rename a second track through the Inspector.
    await $('.timeline-actions button:last-of-type').click();
    const trackButtons = await $$(".track-name-button");
    assert.equal(trackButtons.length, 2);
    await trackButtons[1].click();
    await $("#track-name").setValue("Audio Guide");
    await $('.inspector-content button.primary-wide').click();
    assert.match(await (await $(".track-name-button"))[1].getText(), /Audio Guide/);

    // Verify the AI panel placeholder and timeline zoom controls remain interactive.
    await $('header .top-actions button*=AI Board').click();
    await expect($(".ai-panel h3")).toHaveText("AI planning is not connected yet");
    await $('.ai-panel button[aria-label="Close AI panel"]').click();
    await $('button[aria-label="Zoom timeline out"]').click();
    await expect($(".zoom-readout")).toHaveText("35s");
    await $('button[aria-label="Zoom timeline in"]').click();
    await expect($(".zoom-readout")).toHaveText("30s");

    // Persist the project and create a validated backup.
    await $('header .top-actions button*=Save').click();
    await saveDialog.mockReturnValue(backupPath);
    await $('header .top-actions button*=Backup').click();

    // Close and reopen the actual SQLite-backed .avs project.
    await $('header .top-actions button*=Close').click();
    await openDialog.mockReturnValue(projectPath);
    await $('header .top-actions button*=Open').click();
    await expect(projectHeading).toHaveText("avs-gui-e2e");
    assert.match(await (await $$(".track-name-button"))[1].getText(), /Audio Guide/);

    // Restore the validated backup to a separate destination.
    await $('header .top-actions button*=Close').click();
    await openDialog.mockReturnValue(backupPath);
    await saveDialog.mockReturnValue(restoredPath);
    await $('header .top-actions button*=Restore').click();
    await expect(projectHeading).toHaveText("avs-gui-e2e");
    assert.match(await (await $$(".track-name-button"))[1].getText(), /Audio Guide/);
  });
});
