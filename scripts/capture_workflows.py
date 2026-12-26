"""Check and capture a disposable example project for the website guide."""
from pathlib import Path
import json
import os
import shlex
import subprocess as sp
import sys
import tempfile
import time


def capture(directory, binary, website):
    home = directory/'home'
    project = directory/'demo'
    home.mkdir()
    (project/'src').mkdir(parents=True)
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home),
               XDG_CACHE_HOME=str(home/'.cache'), XDG_CONFIG_HOME=str(home/'.config'),
               XDG_DATA_HOME=str(home/'.local'), NO_COLOR='1', GIT_CONFIG_NOSYSTEM='1',
               LC_ALL='C', SHELL='/bin/zsh', COLUMNS='96')
    output = ['---', 'title: "Terminal walkthrough"', 'order: 9',
              'description: "See the CLI on a small Rust project with an unstaged edit."',
              'published: true', '---', '',
              'These excerpts come from a disposable Rust repository with a committed file, bookmarked src folder and an unstaged TODO. Paths are shortened. The example starts in its root. You can repeat the read-only commands in your own repository.', '']

    def terminal(command, heading, marker, keys=None):
        # The alternate screen is captured in its own tmux server and socket.
        def tmux(*argv, check=True):
            return sp.run(["tmux", "-f", "/dev/null", "-S", str(directory/"session"), *argv],
                          env=env, cwd=project, timeout=8, stdout=sp.PIPE, stderr=sp.PIPE,
                          text=True, check=check).stdout
        try:
            tmux("new-session","-d","-s","view","-x","134","-y","16",
                 str(binary),"--no-color",*shlex.split(command))
            for _ in range(70):
                screen=tmux("capture-pane","-p","-t","view")
                if marker in screen:
                    break
                time.sleep(.08)
            else:
                raise RuntimeError(screen)
            if keys:
                tmux("send-keys","-t","view", *keys)
                time.sleep(.25)
                screen=tmux("capture-pane","-p","-t","view")
            screen=screen.replace(str(directory.resolve()), '~').replace(str(directory), '~')
            output.extend(['## '+heading,'','```bash','lla '+command,'```','','```text',
                           *[line.rstrip() for line in screen.splitlines() if line.strip(' │')],'```',''])
        finally:
            tmux("kill-server",check=False)

    def run(*args):
        return sp.check_output(args, env=env, cwd=project, text=True, timeout=30)

    def show(command, title, check, lines=6):
        text = run(binary, *shlex.split(command))
        assert check in text, (command, text[:500])
        text = text.replace(str(directory.resolve()), '~').replace(str(directory), '~')
        if command.startswith('scan '):
            text = text.split('Run lla scan in a terminal to clean up interactively.')[-1].strip()
            assert text and '65' in text, text
        output.extend([f'## {title}', '', '```bash', 'lla '+command, '```', '',
                       '```text', *[s.rstrip() for s in text.strip().splitlines()[:lines]], '```', ''])
        return text

    (project/'Cargo.toml').write_text('[package]\nname = "demo"\nversion = "0.1.0"\n')
    src = project/'src/main.rs'
    src.write_text('fn main() {}\n')
    run('git','init','-q','-b','main')
    run('git','add','.')
    run('git','-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','chore: seed walkthrough')
    src.write_text('// TODO check port\nfn main() {}\n')
    show("--changed -t", 'Review edits', 'main.rs')
    show("src --search TODO -f .rs", 'Check the first match', 'TODO')
    terminal("--changed -F","Preview the patch","Working tree")
    terminal("--explore src","Browse a folder","main.rs")
    show("project", 'Inspect the project', 'Rust', 10)
    show("doctor", 'Check this installation', 'Global settings', 11)
    show("plugin fields", 'Discover typed fields', 'activity_commits', 4)
    run(binary, "jump", "--add","src")
    show("jump --list", 'Look up recent folders', 'demo', 7)
    show("jump src", "Jump to a unique bookmark", "demo/src")
    show("snapshot save src --hash --output before.json", 'Save an inventory', 'Snapshot saved', 9)
    src.write_text('// TODO check host\nfn main() {}\n')
    output.extend(['After changing `port` to `host`, the size is unchanged.', ''])
    show("snapshot diff before.json src", 'Check equal-sized edits', 'content', 13)
    run(binary, 'scan','src','--save','usage.json','--report')
    (project/'src/new.rs').write_bytes(b'x'*65536)
    output.extend(['After `lla scan src --save usage.json --report`, a new file increases disk use.', ''])
    show("scan src --compare usage.json --report", 'Compare disk usage', '', 10)
    stream = sp.Popen([binary,'src','--watch','--ndjson'], cwd=project,env=env,stdout=sp.PIPE,text=True)
    try:
        for line in stream.stdout:
            message=json.loads(line)
            if message['event']=='resync':
                assert message['count']==2 and message['complete']
                output.extend(['## Watch for the end of a frame', '', '```bash', 'lla src --watch --ndjson', '```', '',
                               'After the initial file events, the stream reports the current count.', '', '```json',line.strip(),'```',''])
                break
    finally:
        stream.terminate()
        stream.wait(timeout=3)
    output.append('For the interactive controls see [navigation](/docs/usage/navigation) and [safe cleanup](/docs/usage/disk-scan).')
    (website/'content/docs/guides/terminal-walkthrough.mdx').write_text('\n'.join(output)+'\n')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        capture(Path(directory),Path(sys.argv[1]).resolve(),Path(sys.argv[2]))
