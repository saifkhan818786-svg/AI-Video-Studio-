import os
import pathlib
import socket
import subprocess
import time

from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.common.options import BaseOptions
from selenium.webdriver.support.ui import WebDriverWait


ROOT = pathlib.Path(__file__).resolve().parents[1]
APP = ROOT / "src-tauri" / "target" / "debug" / "ai-video-studio"
PROJECT = pathlib.Path(os.environ["AVS_E2E_PROJECT"])
MEDIA = pathlib.Path(os.environ["AVS_E2E_MEDIA"])
BACKUP = pathlib.Path(os.environ["AVS_E2E_BACKUP"])
RESTORED = pathlib.Path(os.environ["AVS_E2E_RESTORED"])
ARTIFACTS = pathlib.Path(os.environ.get("AVS_E2E_ARTIFACTS", "artifacts"))
ARTIFACTS.mkdir(parents=True, exist_ok=True)


class TauriOptions(BaseOptions):
    @property
    def default_capabilities(self):
        return {"browserName": "wry"}

    def to_capabilities(self):
        return self._caps.copy()


def wait_for_port(host: str, port: int, timeout: int = 30) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with socket.create_connection((host, port), timeout=1):
                return
        except OSError:
            time.sleep(0.25)
    raise TimeoutError(f"tauri-driver did not open {host}:{port}")


def choose_native_path(path: pathlib.Path) -> None:
    """Enter an absolute path in the GTK native file chooser."""
    time.sleep(0.6)
    subprocess.run(["xdotool", "key", "--clearmodifiers", "ctrl+l"], check=True)
    time.sleep(0.25)
    subprocess.run(
        ["xdotool", "type", "--clearmodifiers", "--delay", "1", str(path)],
        check=True,
    )
    subprocess.run(["xdotool", "key", "Return"], check=True)
    time.sleep(1.0)


def text_of(driver, selector: str) -> str:
    return driver.find_element(By.CSS_SELECTOR, selector).text


def main() -> None:
    if not APP.is_file():
        raise FileNotFoundError(f"Debug desktop binary not found: {APP}")
    if not MEDIA.is_file():
        raise FileNotFoundError(f"Media fixture not found: {MEDIA}")

    driver_log_path = ARTIFACTS / "tauri-driver.log"
    driver_log = driver_log_path.open("w", encoding="utf-8")
    driver_env = os.environ.copy()
    driver_env["RUST_LOG"] = "tauri_driver=debug"
    driver_process = subprocess.Popen(
        ["tauri-driver", "--port", "4444", "--native-port", "4445"],
        stdout=driver_log,
        stderr=subprocess.STDOUT,
        env=driver_env,
    )
    driver = None

    try:
        wait_for_port("127.0.0.1", 4444)
        options = TauriOptions()
        options.set_capability("tauri:options", {"application": str(APP)})
        driver = webdriver.Remote(
            command_executor="http://127.0.0.1:4444/",
            options=options,
        )
        wait = WebDriverWait(driver, 20)

        heading = (By.CSS_SELECTOR, "header .project-heading h1")
        wait.until(lambda d: d.find_element(*heading).text == "No project open")

        # Create a real .avs project through the visible New button and native save dialog.
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:nth-of-type(1)").click()
        choose_native_path(PROJECT)
        wait.until(lambda d: d.find_element(*heading).text == "avs-gui-e2e")

        # Import a real fixture path through the native Import file chooser.
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:nth-of-type(3)").click()
        choose_native_path(MEDIA)
        wait.until(lambda d: "acceptance-fixture.mp4" in text_of(d, ".asset-row"))

        # Add a track and clip from the media bin, then trim it in the Inspector.
        driver.find_element(By.CSS_SELECTOR, 'button[title="Add to timeline"]').click()
        clip_selector = 'button[title*="drag to move"]'
        wait.until(lambda d: d.find_element(By.CSS_SELECTOR, clip_selector).is_displayed())
        driver.find_element(By.CSS_SELECTOR, clip_selector).click()
        source_in = driver.find_element(By.ID, "source-in-frame")
        source_out = driver.find_element(By.ID, "source-out-frame")
        source_in.clear()
        source_in.send_keys("10")
        source_out.clear()
        source_out.send_keys("100")
        driver.find_element(By.CSS_SELECTOR, ".inspector-content button.primary-wide").click()
        wait.until(lambda d: "90f" in d.find_element(By.CSS_SELECTOR, clip_selector).text)

        # Exercise Rust-backed undo and redo controls.
        driver.find_element(By.CSS_SELECTOR, 'button[aria-label="Undo (Ctrl+Z)"]').click()
        driver.find_element(By.CSS_SELECTOR, 'button[aria-label="Redo (Ctrl+Shift+Z)"]').click()

        # Add and rename a second track.
        driver.find_element(By.CSS_SELECTOR, ".timeline-actions button:last-of-type").click()
        wait.until(lambda d: len(d.find_elements(By.CSS_SELECTOR, ".track-name-button")) == 2)
        driver.find_elements(By.CSS_SELECTOR, ".track-name-button")[1].click()
        track_name = driver.find_element(By.ID, "track-name")
        track_name.clear()
        track_name.send_keys("Audio Guide")
        driver.find_element(By.CSS_SELECTOR, ".inspector-content button.primary-wide").click()
        wait.until(
            lambda d: "Audio Guide"
            in d.find_elements(By.CSS_SELECTOR, ".track-name-button")[1].text
        )

        # Verify AI Board open/close and timeline zoom controls.
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:last-of-type").click()
        wait.until(
            lambda d: d.find_element(By.CSS_SELECTOR, ".ai-panel h3").text
            == "AI planning is not connected yet"
        )
        driver.find_element(By.CSS_SELECTOR, '.ai-panel button[aria-label="Close AI panel"]').click()
        driver.find_element(By.CSS_SELECTOR, 'button[aria-label="Zoom timeline out"]').click()
        wait.until(lambda d: text_of(d, ".zoom-readout") == "35s")
        driver.find_element(By.CSS_SELECTOR, 'button[aria-label="Zoom timeline in"]').click()
        wait.until(lambda d: text_of(d, ".zoom-readout") == "30s")

        # Save and create a validated backup using the native save dialog.
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:nth-of-type(5)").click()
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:nth-of-type(6)").click()
        choose_native_path(BACKUP)
        wait.until(lambda d: "Validated backup created" in text_of(d, ".statusbar"))

        # Close and reopen the original .avs project.
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:nth-of-type(4)").click()
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:nth-of-type(2)").click()
        choose_native_path(PROJECT)
        wait.until(lambda d: d.find_element(*heading).text == "avs-gui-e2e")
        wait.until(
            lambda d: "Audio Guide"
            in d.find_elements(By.CSS_SELECTOR, ".track-name-button")[1].text
        )

        # Restore the validated backup to a different destination.
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:nth-of-type(4)").click()
        driver.find_element(By.CSS_SELECTOR, "header .top-actions button:nth-of-type(7)").click()
        choose_native_path(BACKUP)
        choose_native_path(RESTORED)
        wait.until(lambda d: d.find_element(*heading).text == "avs-gui-e2e")
        wait.until(
            lambda d: "Audio Guide"
            in d.find_elements(By.CSS_SELECTOR, ".track-name-button")[1].text
        )

        print("PASS: real Tauri desktop UI completed create/import/trim/history/track/save/reopen/backup/restore.")
    except Exception:
        if driver is not None:
            try:
                driver.save_screenshot(str(ARTIFACTS / "desktop-acceptance-failure.png"))
            except Exception:
                pass
        raise
    finally:
        if driver is not None:
            try:
                driver.quit()
            except Exception:
                pass
        driver_process.terminate()
        try:
            driver_process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            driver_process.kill()
            driver_process.wait(timeout=5)
        driver_log.close()


if __name__ == "__main__":
    main()
