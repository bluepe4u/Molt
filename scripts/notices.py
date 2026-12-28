"""Generate the shared desktop notices. Run after cargo fetch --locked.

Cargo supplies the matching source trees. For omissions in published crates,
assets/licenses/index.json records release sources and the few explicitly
reviewed later texts. See #71 for the provisional dispatch exception.
"""
import argparse
from collections import defaultdict
import hashlib
import html
import json
from pathlib import Path
import re
import subprocess as sp
import xml.etree.ElementTree as ET

from package import ROOT, TARGETS

LICENSES = ROOT / 'assets/licenses'
OUTPUT = ROOT / 'assets/THIRD-PARTY-NOTICES.txt'

# Only these releases have approval to use this particular later commit.
# The index must still explicitly supply the release notice and later files.
OBJC2 = 'https://github.com/madsmtm/objc2'
OBJC2_LATER = f'{OBJC2}/blob/ee9a7ada2131f5944b8750428e265c15632f2a19'
OBJC2_TEXTS = {'objc2/LICENSE-MIT.txt', 'objc2/LICENSE-ZLIB.txt', 'objc2/LICENSE-APACHE.txt'}
OBJC2_MIT = {'block2 0.6.2', 'objc2 0.6.5', 'objc2-encode 4.1.0', 'objc2-foundation 0.3.2'}
OBJC2_TRIPLE = {
    'dispatch2 0.3.1', 'objc2-app-kit 0.3.2', 'objc2-core-foundation 0.3.2',
    'objc2-core-graphics 0.3.2', 'objc2-core-location 0.3.2', 'objc2-user-notifications 0.3.2',
}
DISPATCH_RELEASE = '82d6c7a5b75dc0c71c3f46f87bb6c16a476f7748'

# Exact expressions from the reviewed Cargo inventory. Inclusion here records
# what was inspected, not a choice between alternatives or release approval.
EXPRESSIONS = {
    '0BSD OR MIT OR Apache-2.0',
    'Apache-2.0',
    'Apache-2.0 AND ISC',
    'Apache-2.0 AND MIT',
    'Apache-2.0 OR BSL-1.0',
    'Apache-2.0 OR ISC OR MIT',
    'Apache-2.0 OR MIT',
    'Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT',
    'Apache-2.0/MIT',
    'BSD-2-Clause OR Apache-2.0',
    'BSD-2-Clause OR Apache-2.0 OR MIT',
    'BSD-3-Clause',
    'BSD-3-Clause OR Apache-2.0',
    'BSL-1.0',
    'CDLA-Permissive-2.0',
    'ISC',
    'MIT',
    'MIT / Apache-2.0',
    'MIT OR Apache-2.0',
    'MIT OR Apache-2.0 OR Zlib',
    'MIT OR Zlib OR Apache-2.0',
    'MIT/Apache-2.0',
    '(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0',
    '(MIT OR Apache-2.0) AND Unicode-3.0',
    'Unicode-3.0',
    'Unlicense OR MIT',
    'Zlib',
    'Zlib OR Apache-2.0 OR MIT',
}

# Glutin generates bindings from these registry inputs during the build.
BINDING_INPUTS = {'gl_generator', 'khronos_api'}
KHRONOS_XML = {'api/xml/gl.xml', 'api/xml/glx.xml', 'api/xml/wgl.xml', 'api_egl/api/egl.xml'}

# These must survive even when the crate itself still has a license.
BUNDLED = {
    'epaint_default_fonts': {
        'fonts/Hack-Regular.txt', 'fonts/OFL.txt', 'fonts/UFL.txt',
        'fonts/emoji-icon-font-mit-license.txt',
    },
    'khronos_api': KHRONOS_XML,
    'security-framework': {'THIRD_PARTY'},
    'libdbus-sys': {'vendor/dbus/COPYING', 'vendor/dbus/AUTHORS'},
    'ring': {
        'LICENSE-BoringSSL', 'LICENSE-other-bits', 'third_party/fiat/LICENSE',
        'src/polyfill/once_cell/LICENSE-APACHE', 'src/polyfill/once_cell/LICENSE-MIT',
    },
    'wayland-protocols-plasma': {
        'plasma-wayland-protocols/COPYING.LIB',
        'plasma-wayland-protocols/LICENSES/LGPL-2.1-or-later.txt',
    },
}

LICENSE = re.compile(r'(?:(?:un)?licen[cs]e|copying)(?:[-._].*)?$', re.I)
NOTICE = re.compile(r'(?:notices?|copyright|authors|attribution|third[-_ .]?party)(?:[-._].*)?$', re.I)
SOURCE = {'.rs', '.c', '.h', '.cc', '.cpp', '.cxx', '.hpp', '.m', '.mm', '.s', '.asm',
          '.inc', '.pl', '.py', '.sh', '.js', '.java', '.glsl', '.wgsl'}
# Keep adjacent Rust doc comments separate from a // license header.
HEADER = re.compile(r'/\*.*?\*/|(?:^[ \t]*//[!/][^\n]*(?:\n|$))+|'
                    r'(?:^[ \t]*(?://(?![!/])|[#@](?= |$))[^\n]*(?:\n|$))+', re.M | re.S)
# W3C attributions and short notices are separate comments beside the grant.
TERMS = re.compile(r'\b(?:permission|redistribution|granted|permitted|w3c short notice|'
                   r'licensed under the apache license|may be used under the terms)\b', re.I)


def cargo(*args):
    return sp.check_output(['cargo', *args, '--locked'], cwd=ROOT, encoding='utf-8')


def target_tree(target, edges):
    tree = cargo('tree', '--offline', '--color', 'never', '--target', target, '-e', edges,
                 '--prefix', 'none', '--format', '{p}')
    for line in tree.splitlines()[1:]:  # skip Molt itself
        name, version, *_ = line.split()
        yield name, f"{name} {version.removeprefix('v')}"


def dependencies():
    # Metadata locates the sources (and fetches any missing ones), but also
    # includes unused optional dependencies. Select by the actual target trees.
    metadata = json.loads(cargo('metadata', '--format-version=1'))
    packages = {}
    for p in metadata['packages']:
        key = f"{p['name']} {p['version']}"
        if key in packages:
            raise ValueError(f'{key}: ambiguous package sources')
        packages[key] = p
    selected = set()
    for target in sorted(TARGETS):
        crates = {key for _, key in target_tree(target, 'normal')}
        if not crates:
            raise ValueError(f'{target}: empty Cargo dependency tree')
        crates.update(key for name, key in target_tree(target, 'normal,build') if name in BINDING_INPUTS)
        print(f'{target}: {len(crates)} crates')
        selected.update(crates)
    print(f'All targets: {len(selected)} distinct crates')
    return {key: packages[key] for key in sorted(selected)}


def decode(data):
    return data.decode('utf-8').replace('\r\n', '\n').replace('\r', '\n')


def cargo_revision(crate, package):
    root = Path(package['manifest_path']).parent
    try:
        revision = json.loads((root / '.cargo_vcs_info.json').read_bytes())['git']['sha1']
        if re.fullmatch(r'[0-9a-f]{40}', revision):
            return revision
    except (OSError, ValueError, KeyError, TypeError) as error:
        raise ValueError(f'{crate}: cannot read Cargo revision') from error
    raise ValueError(f'{crate}: invalid Cargo revision')


def stored_texts(directory, crate, entry):
    files = {}
    for name, expected in entry['files'].items():
        path = directory / name
        if not path.resolve().is_relative_to(directory.resolve()) or not path.is_file():
            raise ValueError(f'{crate}: missing stored text {name}')
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f'{crate}: SHA-256 mismatch for {name}')
        files[f"{entry['source']}/{path.name}"] = decode(data)
    return files


def later_texts(directory, crate, entry, revision):
    if (entry['source'] != f'{OBJC2}/blob/{revision}' or not entry.get('notice_only')
            or set(entry['files']) != {'objc2/LICENSE.md'}):
        raise ValueError(f'{crate}: missing release explanation')
    later = entry.get('later')
    required = OBJC2_TEXTS if crate in OBJC2_TRIPLE else {'objc2/LICENSE-MIT.txt'}
    if (not isinstance(later, dict) or later.get('source') != OBJC2_LATER
            or set(later.get('files', {})) != required):
        raise ValueError(f'{crate}: missing or unapproved later license texts')
    return {f'License text from a later commit (release {revision}) | {url}': value
            for url, value in stored_texts(directory, crate, later).items()}


def indexed_texts(directory, packages):
    index = {}
    for entry in json.loads((directory / 'index.json').read_bytes()):
        for crate in entry['crates']:
            if crate not in packages:
                raise ValueError(f'{crate}: index version absent from locked target trees')
            if crate in index:
                raise ValueError(f'{crate}: duplicate index entry')
            revision = cargo_revision(crate, packages[crate])
            source = entry['source']
            repository = packages[crate]['repository'].split('/tree/')[0].rstrip('/')
            prefix = f'{repository}/blob/{revision}'
            if not (source + '/').startswith(prefix + '/'):
                raise ValueError(f'{crate}: index source does not match Cargo revision')
            if OBJC2_TEXTS.intersection(entry['files']):
                raise ValueError(f'{crate}: later license texts require an explicit later source')
            files = stored_texts(directory, crate, entry)
            notice_only = entry.get('notice_only', False)
            if crate in OBJC2_MIT or crate in OBJC2_TRIPLE:
                files.update(later_texts(directory, crate, entry, revision))
                notice_only = False
            elif 'later' in entry:
                raise ValueError(f'{crate}: later license source not allowed')
            index[crate] = files, notice_only
    return index


def khronos_notice(path):
    # EGL uses an XML comment, the other registries use <comment> elements.
    parser = ET.XMLParser(target=ET.TreeBuilder(insert_comments=True))
    registry = ET.parse(path, parser).getroot()
    return '\n\n'.join(node.text for node in registry
                       if node.tag in (ET.Comment, 'comment') and node.text
                       and 'copyright' in node.text.lower() and TERMS.search(node.text))


def source_notices(path, keep_all):
    data = path.read_bytes()
    if b'copyright' not in data.lower() and b'\xc2\xa9' not in data:
        return
    for match in HEADER.finditer(decode(data)):
        block = match[0]
        if ('copyright' in block.lower() or '©' in block) and (keep_all or TERMS.search(block)):
            yield block


def crate_texts(package):
    root = Path(package['manifest_path']).parent
    required = BUNDLED.get(package['name'], set())
    files = {}
    for path in root.rglob('*'):
        if not path.is_file():
            continue
        name = path.relative_to(root).as_posix()
        if package['name'] == 'khronos_api' and name in KHRONOS_XML:
            files[name] = khronos_notice(path)
        elif (name in required or name == package.get('license_file')
              or path.parent.name.upper() == 'LICENSES'
              or (LICENSE.fullmatch(path.name) and path.suffix != '.rs')
              or NOTICE.fullmatch(path.name) or path.name.endswith('_LICENSE')):
            files[name] = decode(path.read_bytes())
        elif package['name'].startswith('wayland-') and path.suffix == '.xml':
            # Protocol bindings are generated from XML with its own terms.
            for i, element in enumerate(ET.parse(path).findall('copyright'), 1):
                if element.text:
                    files[f'{name} (copyright {i})'] = element.text
        elif path.suffix.lower() in SOURCE:
            # ring and vendored D-Bus also rely on short copyright-only headers.
            keep_all = package['name'] == 'ring' or (package['name'] == 'libdbus-sys'
                                                     and name.startswith('vendor/dbus/dbus/'))
            for i, block in enumerate(source_notices(path, keep_all), 1):
                files[f'{name} (notice {i})'] = block
    return files


def collect(packages, directory):
    index = indexed_texts(directory, packages)
    inventory = []
    texts = defaultdict(list)
    errors = []
    for crate, package in sorted(packages.items()):
        expression = package['license']
        if expression not in EXPRESSIONS:
            errors.append(f'{crate}: unreviewed license expression {expression!r}')
        project = package['repository'] or f"https://crates.io/crates/{package['name']}/{package['version']}"
        files = crate_texts(package)
        missing = BUNDLED.get(package['name'], set()) - files.keys()
        if missing:
            errors.append(f'{crate}: missing bundled text {", ".join(sorted(missing))}')
        # Neither nested font terms nor a NOTICE alone covers the crate.
        root = Path(package['manifest_path']).parent
        local_license = any(name == package.get('license_file')
                            or ('/' not in name and LICENSE.fullmatch(name) and (root / name).is_file())
                            for name in files)
        stored, notice_only = index.get(crate, ({}, False))
        stored_license = not notice_only and any(LICENSE.fullmatch(Path(f).name) for f in stored)
        if not local_license and not stored_license:
            if (crate == 'dispatch 0.2.0' and expression == 'MIT'
                    and project == 'http://github.com/SSheldon/rust-dispatch'
                    and cargo_revision(crate, package) == DISPATCH_RELEASE):
                project = (f'https://github.com/SSheldon/rust-dispatch/tree/{DISPATCH_RELEASE}'
                           ' | The project publishes no license text.')
            else:
                errors.append(f'{crate}: missing license text' + (' (upstream notice only)' if notice_only else ''))
        inventory.append(f'{crate} | {expression} | {project}')
        files.update(stored)
        for name, value in files.items():
            if not value.strip():
                errors.append(f'{crate}: empty text {name}')
            texts[value].append(f'{crate} | {name}')
    if errors:
        raise ValueError('\n'.join(errors))
    return inventory, texts


def rust_notices(directory, texts):
    """Keep Rust's library inventory separate from Molt's target trees.

    The toolchain report includes other platforms and build-time dependencies.
    Move its preformatted texts into the same exact-text groups as crate files.
    """
    for name in ('MIT', 'Apache-2.0', 'LLVM-exception', 'Unicode-3.0', 'BSD-2-Clause'):
        path = directory / 'licenses' / f'{name}.txt'
        texts[decode(path.read_bytes())].append(f'Rust standard library | licenses/{path.name}')

    report = decode((directory / 'COPYRIGHT-library.html').read_bytes())
    header, *entries = report.split('<h3>')
    if not entries or 'id="in-tree-files"' not in header:
        raise ValueError('unrecognized Rust standard library copyright report')

    def plain(fragment):
        content = html.unescape(re.sub(r'<[^>]+>', '', fragment))
        return '\n'.join(line.strip() for line in content.splitlines() if line.strip())

    inventory = [plain(header.partition('<body>')[-1])]
    for entry in entries:
        crate, details = entry.split('</h3>', 1)
        inventory.append(plain(crate + '\n' + details.split('<details>', 1)[0]).removesuffix('\nNotices:'))
        notices = re.findall(r'<summary><code>([^<]+)</code></summary>\s*<pre>\n(.*?)\n +</pre>', details, re.S)
        if len(notices) != details.count('<details>') or len(notices) != details.count('<pre>'):
            raise ValueError(f'{crate}: unrecognized Rust notice format')
        for name, content in notices:
            texts[html.unescape(content)].append(f'Rust standard library | {plain(crate)} | {name}')
    return '\n\n'.join(inventory)


def render(inventory, texts):
    # Group whole texts only. Never strip whitespace, replace a name, or
    # compare just the part following a copyright line.
    sections = ['Molt third-party notices', *inventory, 'License and notice texts']
    for value, sources in sorted(texts.items(), key=lambda item: sorted(item[1])):
        if not value.strip():
            raise ValueError(f'{sources[0]}: empty text')
        sections.append('=' * 72 + '\n' + '\n'.join(sorted(sources)) + '\n\n' + value)
    output = '\n\n'.join(sections).encode('utf-8')
    return output if output.endswith(b'\n') else output + b'\n'


def generate():
    crates, texts = collect(dependencies(), LICENSES)
    sysroot = sp.check_output(['rustc', '--print', 'sysroot'], encoding='utf-8').strip()
    rust = sp.check_output(['rustc', '--version'], encoding='utf-8').strip()
    library = rust_notices(Path(sysroot) / 'share/doc/rust', texts)
    return render([
        'Locked desktop dependencies, including procedural macros and the gl_generator and khronos_api build inputs.\n'
        'Source notices can cover optional features and files outside the final executables.\n'
        'Crate and version | License expression | Project\n' + '\n'.join(crates),
        f'Rust standard library | {rust} | https://github.com/rust-lang/rust\n'
        'The toolchain inventory below also covers other targets and build dependencies.',
        library,
    ], texts)


def check(path, expected):
    # Git may check out text files with CRLF on Windows.
    actual = path.read_bytes().replace(b'\r\n', b'\n') if path.is_file() else b''
    if actual and actual == expected:
        return
    toolchain = re.compile(rb'^Rust standard library \| (rustc [^|\n]+) \|', re.M)
    committed, active = toolchain.search(actual), toolchain.search(expected)
    if committed and active and committed[1] != active[1]:
        raise ValueError(f'{path.name} was generated with {committed[1].decode()}. '
                         f'The active compiler is {active[1].decode()}. '
                         'Switch to the recorded compiler and retry. Only run python3 scripts/notices.py '
                         'with a new toolchain for an intentional Rust update.')
    raise ValueError(f'{path.name} missing or stale. Run python3 scripts/notices.py')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true', help='compare without writing')
    args = parser.parse_args()
    try:
        data = generate()
        if args.check:
            check(OUTPUT, data)
        else:
            OUTPUT.write_bytes(data)
        print(f'{OUTPUT.name}: {len(data)} bytes')
    except (OSError, ValueError) as error:
        raise SystemExit(str(error)) from error


if __name__ == '__main__':
    main()
