"""Collect the locked normal dependencies of every Molt desktop package."""
import json
import subprocess as sp

from package import ROOT, TARGETS


def cargo(*args):
    return sp.check_output(['cargo', *args, '--locked'], cwd=ROOT, encoding='utf-8')


def dependencies():
    # Metadata locates the sources (and fetches any missing ones), but also
    # includes unused optional dependencies. Select by the actual target trees.
    metadata = json.loads(cargo('metadata', '--format-version=1'))
    packages = {(p['name'], p['version']): p for p in metadata['packages']}
    selected = set()
    for target in sorted(TARGETS):
        tree = cargo('tree', '--offline', '--target', target, '-e', 'normal',
                     '--prefix', 'none', '--format', '{p}')
        crates = set()
        for line in tree.splitlines()[1:]:  # skip Molt itself
            name, version, *_ = line.split()
            crates.add((name, version.removeprefix('v')))
        print(f'{target}: {len(crates)} crates')
        selected.update(crates)
    print(f'All targets: {len(selected)} distinct crates')
    return [packages[key] for key in sorted(selected)]


if __name__ == '__main__':
    dependencies()
