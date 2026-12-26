"""Regenerate help and completion artifacts with one local binary. No network."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SHELLS = dict(bash='lla.bash', zsh='_lla', fish='lla.fish',
              powershell='lla.ps1', elvish='lla.elv')


def generate(args, home):
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home), NO_COLOR='1',
               APPDATA=str(home/'appdata'), LOCALAPPDATA=str(home/'local'),
               XDG_CONFIG_HOME=str(home/'.config'), XDG_CACHE_HOME=str(home/'.cache'))

    def cli(*argv):
        return subprocess.check_output([args.binary.resolve(), *argv], text=True,
                                       cwd=home, env=env, timeout=20).rstrip('\n')

    def save(path, data):
        data = data.rstrip() + '\n'
        if args.check:
            if not path.exists() or path.read_text() != data:
                raise SystemExit(f'Out of date: {path}')
        else:
            path.write_text(data)

    version = cli('--version').split()[-1]
    target = args.preview or version
    if not re.fullmatch(r'(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}(?:-preview\.[1-9][0-9]*)?', target):
        raise SystemExit('Expected a stable or preview version, such as 0.9.4 or 0.9.4-preview.1')
    parts = ['Generated from the built-in help. Run `lla --help` to check the installed version.']
    seen = set()

    def walk(argv):
        name = ' '.join(['lla', *argv])
        if name in seen:
            return
        seen.add(name)
        text = cli(*argv, '--help')
        body = '\n'.join(line.rstrip() for line in text[text.index('USAGE:'):].splitlines())
        parts.append(f'## {name}\n\n```text\n{body}\n```')
        if 'SUBCOMMANDS:' in body:
            for child in re.findall(r'^    ([\w-]+)\b', body.split('SUBCOMMANDS:')[-1], re.M):
                if child != 'help':
                    walk([*argv, child])

    walk([])
    plugins = json.loads((ROOT/'lla/src/plugin/catalog.json').read_text())
    lines = ['## Bundled providers', '',
             '| Package | Runtime | Purpose | Query fields |', '| --- | --- | --- | --- |']
    for manifest in plugins:
        p = manifest['plugin']
        fields = ', '.join(f"`{f['name']}`" for f in manifest.get('fields', [])
                           if f.get('sortable') or f.get('filterable')) or '—'
        desc = p['description'].replace('|', '&#124;').replace('<', '&lt;')
        lines.append(f"| `{p['name']}` | {p['runtime']} | {desc} | {fields} |")
    parts.append('\n'.join(lines))
    body = '\n\n'.join(parts)
    save(ROOT/'docs/generated-reference.md', '# Built-in commands and options\n\n' + body)
    for shell, filename in SHELLS.items():
        save(ROOT/'completions'/filename, cli('completion', shell))
    if args.website:
        save(args.website/'content/docs/reference/generated.mdx',
             '---\ntitle: "Built-in help"\ndescription: "CLI flags, subcommands and typed plugin fields."\norder: 2\npublished: true\n---\n\n'+body)
        save(args.website/'config/cli.json', json.dumps(dict(version=target, plugins=len(plugins)), indent=2))
    print(f'{len(seen)} help pages, {len(plugins)} manifests and {len(SHELLS)} shells. Binary {version}, documentation {target}.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('--website', type=Path)
    parser.add_argument('--preview', help='Local documentation target before release preparation')
    parser.add_argument('--check', action='store_true')
    with tempfile.TemporaryDirectory() as directory:
        generate(parser.parse_args(), Path(directory))
