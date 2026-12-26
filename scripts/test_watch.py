"""Bounded integration checks for watch and terminal recovery on Unix."""
from pathlib import Path
import json
import os
import pty
import select
import subprocess as sp
import sys
import tempfile
import termios
import time

binary = Path(sys.argv[1]).resolve()


def frame(proc):
    deadline = time.monotonic() + 8
    records = []
    while time.monotonic() < deadline:
        if not select.select([proc.stdout], [], [], 0.3)[0]:
            continue
        line = proc.stdout.readline()
        if not line:
            raise AssertionError(f"unexpected exit {proc.poll()} {records}")
        item = json.loads(line)
        records.append(item)
        if item["event"] in ("resync", "error"):
            return records
    raise AssertionError(f"watch timeout {records}")


def run(home, polling):
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home/".config"),
               XDG_CACHE_HOME=str(home/".cache"), TERM="xterm-256color")
    if polling:
        env["LLA_WATCH_POLL"] = "1"
    directory = home/"watch"
    directory.mkdir()
    path = directory/"demo.rs"
    path.write_text("old")
    flags = [binary, "--watch", "--ndjson", "-f", ".rs"]
    proc = sp.Popen(flags, cwd=directory, env=env, stdout=sp.PIPE, bufsize=0)
    try:
        assert frame(proc)[0]["event"] == "initial"
        for i in range(10):
            tmp = directory/"temp"
            tmp.write_text(f"new {i}")
            tmp.replace(path)
        changes = frame(proc)
        assert changes[0]["event"] == "change", changes
        renamed = path.rename(directory/"new.rs")
        moved = frame(proc)
        assert moved[0]["event"] == "rename", moved
        renamed.unlink()
        assert frame(proc)[0]["event"] == "remove"
        directory.rename(home/"removed")
        assert frame(proc)[0]["event"] == "error"
        assert proc.wait(timeout=3) != 0
    finally:
        if proc.poll() is None:
            proc.kill()
        proc.wait()
    directory.mkdir()
    sp.run(["git", "init", "-q"], cwd=directory, env=env, check=True)
    path.write_text("new")
    proc = sp.Popen([*flags, "--changed"], cwd=directory, env=env, stdout=sp.PIPE, bufsize=0)
    try:
        initial = frame(proc)
        assert initial[0]["entry"]["index"] == "?", initial
        sp.run(["git", "add", "demo.rs"], cwd=directory, env=env, check=True)
        staged = frame(proc)
        assert staged[0]["entry"]["index"] == "A", staged
        proc.stdout.close()
        proc.wait(timeout=3)
    finally:
        if proc.poll() is None:
            proc.kill()
        proc.wait()
    master, slave = pty.openpty()
    before = termios.tcgetattr(slave)
    proc = sp.Popen([binary, "-t", "--watch", "--no-color"], cwd=directory, env=env,
                    stdin=slave, stdout=slave, stderr=slave)
    try:
        deadline = time.monotonic() + 6
        data = b""
        while time.monotonic() < deadline:
            if select.select([master], [], [], 0.25)[0]:
                data += os.read(master, 4096)
                if b"q quit" in data:
                    break
        assert b"q quit" in data, data[-300:]
        os.write(master, b"q")
        assert proc.wait(timeout=4) == 0
        assert termios.tcgetattr(slave) == before
    finally:
        if proc.poll() is None:
            proc.kill()
        proc.wait()
        os.close(master)
        os.close(slave)
    print("passed", "poll" if polling else "native")


if __name__ == "__main__":
    for poll in (False, True):
        with tempfile.TemporaryDirectory() as temp:
            run(Path(temp), poll)
