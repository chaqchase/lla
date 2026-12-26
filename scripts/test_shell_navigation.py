"""Exercise generated shell functions and native Zsh Tab completion in a disposable home."""
import argparse
import os
from pathlib import Path
import pty
import select
import shutil
import subprocess
import tempfile
import time

from test_finder_pty import control_terminal, resize


def until(fd, marker):
    output = b""
    end = time.monotonic() + 15
    while marker not in output and time.monotonic() < end:
        if select.select([fd], [], [], 0.1)[0]:
            output += os.read(fd, 65536)
    assert marker in output, (marker, output[-1000:])
    return output


def interact(argv, root, env, actions):
    master, slave = pty.openpty()
    resize(slave, 120)
    proc = subprocess.Popen(argv, cwd=root, env=env, stdin=slave, stdout=slave,
                            stderr=slave, preexec_fn=control_terminal)
    try:
        for marker, reply in actions:
            until(master, marker)
            if reply:
                os.write(master, reply)
        deadline=time.monotonic()+5
        while proc.poll() is None and time.monotonic()<deadline:
            if select.select([master],[],[],0.1)[0]:
                os.read(master,65536)
        assert proc.returncode==0,proc.returncode
    finally:
        os.close(master)
        os.close(slave)
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=3)


def verify(binary, home):
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".data"),
               XDG_CACHE_HOME=str(home / ".cache"), PATH=f"{binary.parent}:{os.environ['PATH']}",
               TERM="xterm-256color", NO_COLOR="1", ZDOTDIR=str(home), HISTFILE="/dev/null")
    target = home / "API β"
    child = target / "first folder"
    child.mkdir(parents=True)
    subprocess.run([binary, "jump", "--add", target], cwd=home, env=env, check=True,
                   stdout=subprocess.DEVNULL)
    for shell, run in [
        ("bash", ["bash", "--noprofile", "--norc"]),
        ("zsh", ["zsh", "-f"]),
        ("fish", ["fish", "--no-config"]),
        ("powershell", ["pwsh", "-NoProfile", "-File"]),
    ]:
        script = home / f"test-{shell}.ps1"
        funcs = subprocess.check_output([binary, "shell-init", shell], env=env, cwd=home).decode()
        command = 'j "API β"\npwd\nlcd\npwd\nj missing-name-xyz\npwd > "$HOME/final"\n'
        if shell == "powershell":
            command = command.replace("pwd", "Write-Output (Get-Location).Path")
        script.write_text(funcs + "\n" + command)
        if not shutil.which(run[0]):
            print(f"SKIP {shell}: {run[0]} unavailable")
            continue
        path = os.fsencode(child)
        interact([*run, str(script)], home, env, [
            (os.fsencode(target) + b"\r\n", None),
            (b"first folder", b"\r"),
            (path, None),
        ])
        assert (home / "final").read_text().strip() == str(child)
        (home / "final").unlink()
        print(f"PASS {shell} bookmark jump with spaces and Unicode, interactive lcd, missing match")

    if shutil.which("zsh"):
        folders = home / "paths"
        folders.mkdir()
        (folders / "alpha").mkdir()
        (folders / "second item").mkdir()
        (folders / "third").mkdir()
        completion = home / "_lla"
        completion.write_bytes(subprocess.check_output([binary, "completion", "zsh"], env=env, cwd=home))
        setup = (
            b'fpath=("$HOME" $fpath); autoload -Uz compinit; compinit -D -u; [[ ${_comps[lla]} == _lla ]] || exit 2; '
            b'capture() { print -r -- "$BUFFER" > "$HOME/input"; BUFFER=exit; zle accept-line; }; '
            b"zle -N capture; bindkey '^X?' capture; PS1=ready-%# \r"
        )
        env["PS1"] = "begin%# "
        interact(["zsh", "-f", "-i"], folders, env, [
            (b"begin", setup), (b"ready-%\x1b", b"lla alpha/ sec\t thi\t\x18?"),
        ])
        received = (home / "input").read_text().strip()
        # Zsh may strip an auto-added slash when a space follows it.
        assert received.replace("/ ", " ").rstrip("/") == r"lla alpha second\ item third", received
        print("PASS Zsh Tab completion for second and third folders including a space")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    with tempfile.TemporaryDirectory() as directory:
        verify(parser.parse_args().binary.resolve(strict=True), Path(directory).resolve())
