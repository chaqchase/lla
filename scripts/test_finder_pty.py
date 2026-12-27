"""Focused macOS/Linux PTY smoke tests. Run with a locally built lla binary."""
import argparse
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import struct
import subprocess
import tempfile
import termios
import time

ANSI = re.compile(rb"\x1b\[[?0-9;:]*[a-zA-Z~]")


def resize(fd, width):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 26, width, 0, 0))


def control_terminal():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


class Picker:
    def __init__(self, binary, env, root, *args, auto_color=False):
        self.master, self.slave = pty.openpty()
        resize(self.slave, 134)
        self.before = termios.tcgetattr(self.master)
        self.process = subprocess.Popen(
            [binary, *([] if auto_color else ["--no-color"]), *args, "."],
            cwd=root,
            env=env,
            stdin=self.slave,
            stdout=subprocess.PIPE,
            stderr=self.slave,
            preexec_fn=control_terminal,
        )
        self.screen = b""
        self.raw_screen = b""

    def wait_for(self, text):
        end = time.monotonic() + 8
        data = bytearray()
        while time.monotonic() < end:
            if select.select([self.master], [], [], 0.1)[0]:
                data.extend(os.read(self.master, 65536))
                self.raw_screen = bytes(data)
                self.screen = ANSI.sub(b"", self.raw_screen)
                if text in self.screen:
                    return
            elif self.process.poll() is not None:
                break
        raise AssertionError((text, self.process.poll(), self.screen[-1000:]))

    def press(self, keys):
        os.write(self.master, keys)

    def finish(self, keys, expected):
        self.press(keys)
        deadline = time.monotonic() + 8
        while self.process.poll() is None and time.monotonic() < deadline:
            if select.select([self.master], [], [], 0.05)[0]:
                os.read(self.master, 65536)
        actual = self.process.stdout.read() if self.process.poll() is not None else None
        assert self.process.returncode == 0 and actual == expected, (
            self.process.returncode, actual, expected
        )
        assert termios.tcgetattr(self.master) == self.before, "terminal settings leaked"

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
        os.close(self.master)
        os.close(self.slave)


def check(binary, temp):
    env = dict(os.environ, HOME=str(temp), XDG_CONFIG_HOME=str(temp / ".config"),
               XDG_CACHE_HOME=str(temp / ".cache"), LLA_IMAGES="off", TERM="xterm-256color")
    root = temp / "tree"
    (root / "before").mkdir(parents=True)
    (root / "before" / "note.txt").write_text("preview marker\n")
    with Picker(binary, env, root, "--explore") as app:
        app.wait_for(b"before")
        app.press(b"\r")
        app.wait_for(b"preview marker")
        app.press(b"\t")
        app.wait_for(b"1 marked")
        app.press(b"\x1b[D")
        app.wait_for(b"before")
        app.press(b"\x1bOQ")
        app.wait_for(b"RENAME")
        app.press(b"\x17after\r")
        app.wait_for(b"Renamed to")
        assert (root / "after" / "note.txt").is_file()
        app.press(b"\r")
        app.wait_for(b"preview marker")
        app.press(b"\x1bOR")
        app.wait_for(b"Cancel")
        app.press(b"\r")
        app.wait_for(b"Canceled")
        app.finish(b"\r", b"./after/note.txt\n")
    print("PASS explorer navigation, marks, parent rename, preview and action cancellation")
    with Picker(binary, env, root, "-F") as app:
        app.wait_for(b"note.txt")
        resize(app.slave, 45)
        # Wait for SIGWINCH and its narrow redraw before sending a new
        # escape sequence. Otherwise the two input events race in the PTY.
        app.wait_for("^e edit · …".encode())
        app.press(b"\x1bOP")
        app.wait_for(b"Keyboard help")
        app.press(b" ")
        app.wait_for(b"note.txt")
        app.finish(b"\x03", b"")
    print("PASS narrow resize, help, Ctrl-C and terminal restoration")
    burst = temp / "burst"
    burst.mkdir()
    (burst / "alpha.txt").write_text("initial selection\n")
    (burst / "zulu.txt").write_text("target preview\n")
    # The UI has a controlling terminal even though the chosen path goes to a pipe.
    terminal_env = {k: v for k, v in env.items() if k not in ("CLICOLOR", "CLICOLOR_FORCE", "NO_COLOR")}
    for mono in (False, True):
        settings = dict(terminal_env, NO_COLOR="1") if mono else terminal_env
        with Picker(binary, settings, burst, "-F", auto_color=True) as app:
            app.wait_for(b"initial selection")
            has_color = re.search(rb"\x1b\[[0-9;]*(?:3[0-9]|9[0-7])(?:;[0-9;]*)?m", app.raw_screen)
            assert bool(has_color) != mono, (mono, app.raw_screen[:500])
            app.finish(b"\r", b"./alpha.txt\n")
    print("PASS terminal palette and NO_COLOR with an undecorated piped selection")
    with Picker(binary, env, burst, "-F") as app:
        # The preview confirms alpha is selected. Send the entire query and
        # Enter in one write, without waiting for an intermediate redraw.
        app.wait_for(b"initial selection")
        app.finish(b"zulu.txt\r", b"./zulu.txt\n")
    print("PASS query and Enter in one write pick the new match")
    with Picker(binary, env, burst, "-F") as app:
        app.wait_for(b"Type to search")
        app.press(b"zulu")
        app.wait_for(b"target preview")
        app.finish(b"\x17alpha.txt\x03", b"")
    print("PASS typing from the first prompt and canceling during a query change")
    native = temp / "native"
    native.mkdir()
    name = b"with space\nline.bin"
    if os.uname().sysname == "Linux":
        name += b"\xff"
    with open(os.fsencode(native) + b"/" + name, "wb") as out:
        out.write(b"contents\n")
    with Picker(binary, env, native, "-F", "--print0") as app:
        app.wait_for(b"line.bin")
        app.finish(b"\r", b"./" + name + b"\0")
    print("PASS native filename with embedded newline and exact NUL output")
    git = temp / "git"
    git.mkdir()
    subprocess.run(["git", "init", "-q"], cwd=git, env=env, check=True)
    (git / "change.txt").write_text("git marker\n")
    subprocess.run(["git", "add", "--", "change.txt"], cwd=git, env=env, check=True)
    with Picker(binary, env, git, "--changed", "-F") as app:
        app.wait_for(b"+git marker")
        app.finish(b"\r", b"./change.txt\n")
    print("PASS staged patch and Enter-to-pick before the first Git commit")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    options = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        check(options.binary.resolve(strict=True), Path(directory))
