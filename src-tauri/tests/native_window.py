"""Verify the native window, React studio layout, and real Tauri IPC in isolation."""

from contextlib import contextmanager
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import time


@contextmanager
def isolated_home():
    # WebView2 can briefly retain profile locks after the host has exited.
    directory = tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"])
    try:
        yield directory.name
    finally:
        deadline = time.monotonic() + 10
        while True:
            try:
                directory.cleanup()
                break
            except OSError as error:
                # The last WebView2 process may also recreate a cache entry while
                # rmtree is walking the profile (ERROR_DIR_NOT_EMPTY).
                transient = getattr(error, "winerror", None) in (5, 32, 33, 145)
                if sys.platform != "win32" or not transient or time.monotonic() >= deadline:
                    raise
                time.sleep(0.25)


def windows_studio_visible(pid):
    """Only accept the CI process's top-level window, even if TinyBar is already running."""
    import ctypes
    from ctypes import wintypes

    user32 = ctypes.WinDLL("user32", use_last_error=True)
    window_callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user32.EnumWindows.argtypes = [window_callback, wintypes.LPARAM]
    user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user32.IsWindowVisible.argtypes = [wintypes.HWND]
    user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    found = False

    @window_callback
    def visit(hwnd, _):
        nonlocal found
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd):
            title = ctypes.create_unicode_buffer(256)
            user32.GetWindowTextW(hwnd, title, len(title))
            found = title.value == "TinyBar"
        return not found

    user32.EnumWindows(visit, 0)
    return found


def describe_platform():
    if sys.platform == "win32":
        # Windows 10 and 11 both report NT 10.0, as do recent Server releases.
        version = sys.getwindowsversion()
        system = f"Windows build {version.build} (product type {version.product_type})"
    else:
        system = platform.platform()
    return f"{system}, {platform.machine()}"


def main():
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Run only on an isolated CI worker")
    linux = sys.platform.startswith("linux")
    backend = os.environ["GDK_BACKEND"] if linux else sys.platform
    if linux and backend not in ("wayland", "x11"):
        raise RuntimeError("Run only on the private Xvfb or Weston CI display")
    if linux and (os.environ.get("XDG_SESSION_TYPE") != backend or
                  (backend == "wayland" and os.environ.get("DISPLAY")) or
                  (backend == "x11" and os.environ.get("WAYLAND_DISPLAY"))):
        raise RuntimeError("The test display must match GDK_BACKEND without fallback")

    binary = Path("target/debug/tinybar-ci-smoke").resolve()
    if sys.platform == "win32":
        binary = binary.with_suffix(".exe")
    with isolated_home() as home:
        root = Path(home)
        (root / ".tinybar-ci").touch()
        env = dict(os.environ, HOME=home, WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"))
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = "--disable-background-networking"
        for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"):
            env.pop(key, None)
        if backend == "wayland":
            env["WAYLAND_DEBUG"] = "client"
        # A separate reader avoids seeking the application's own stderr descriptor.
        trace = Path(home) / "window.log"
        with trace.open("wb") as output, trace.open("rb") as reader:
            app = subprocess.Popen([binary], cwd=root, env=env, stderr=output)
            try:
                deadline = time.monotonic() + 30
                tail = b""
                sent_shortcut = False
                # The ready file also requires Tauri's native is_visible() on all platforms.
                ready = backend == "darwin"
                while time.monotonic() < deadline:
                    if app.poll() is not None:
                        raise RuntimeError(f"TinyBar exited during startup: {app.returncode}")
                    if backend == "win32":
                        ready = windows_studio_visible(app.pid)
                    elif backend == "wayland":
                        data = tail + reader.read()
                        ready = ready or b'.set_title("TinyBar")' in data
                        tail = data[-32:]
                    elif backend == "x11":
                        ready = subprocess.run(
                            ["xdotool", "search", "--onlyvisible", "--all", "--pid", str(app.pid),
                             "--name", "^TinyBar$"],
                            timeout=3,
                        ).returncode == 0
                    marker = root / "react-ready"
                    if not marker.is_file() or marker.read_bytes() != b"TinyBar":
                        time.sleep(0.1)
                        continue
                    if backend == "x11" and env.get("TINYBAR_XVFB_TEST") == "1" and not sent_shortcut:
                        # The Rust probe has confirmed six grabs and requested hide.
                        # Wait for the server to unmap the window before sending input.
                        if not ready:
                            subprocess.run(["xdotool", "key", "--delay", "60", "alt+shift+space"],
                                           check=True, timeout=3)
                            sent_shortcut = True
                        time.sleep(0.1)
                        continue
                    if ready:
                        time.sleep(2)
                        if app.poll() is None:
                            (root / "quit").touch()
                            if app.wait(timeout=10) != 0:
                                raise RuntimeError(f"TinyBar failed to exit cleanly: {app.returncode}")
                            print(f"TinyBar opened on {backend} ({describe_platform()}), "
                                  "React rendered and IPC responded")
                            return
                    time.sleep(0.2)
                raise TimeoutError(f"TinyBar did not finish startup on {backend} (native={ready})")
            except Exception:
                reader.seek(max(0, trace.stat().st_size - 4000))
                print(reader.read().decode(errors="replace"))
                raise
            finally:
                if app.poll() is None:
                    app.terminate()
                    try:
                        app.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        app.kill()
                        app.wait()


if __name__ == "__main__":
    main()
