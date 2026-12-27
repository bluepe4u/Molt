"""Temporary: run sign-macos.py with real ditto and codesign, and stand-ins for Apple's service."""
import importlib.util, json, subprocess as sp, plistlib, shutil
from pathlib import Path
spec = importlib.util.spec_from_file_location('s', 'scripts/sign-macos.py')
s = importlib.util.module_from_spec(spec); spec.loader.exec_module(s)
version = s.tomllib.loads(Path('Cargo.toml').read_text())['package']['version']
folder = s.ROOT / 'dist' / s.TARGET
app = s.ROOT / 'dist/stage/Molt.app'
(app / 'Contents/MacOS').mkdir(parents=True); folder.mkdir(parents=True)
Path('dist/hello.c').write_text('#include <stdio.h>\nint main(){puts("hello");}\n')
sp.run(['cc', '-o', app / 'Contents/MacOS/molt', 'dist/hello.c'], check=True)
(app / 'Contents/Info.plist').write_bytes(plistlib.dumps(dict(CFBundleExecutable='molt', CFBundleIdentifier='com.github.bluepe4u.molt')))
sp.run(['codesign', '--force', '--sign', '-', app], check=True)
package = folder / f'molt-v{version}-{s.TARGET}.zip'
sp.run(['ditto', '-c', '-k', '--keepParent', app, package], check=True)
commit = sp.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
(folder / 'build.json').write_text(json.dumps(dict(version=version, target=s.TARGET, commit=commit, dirty=False, package=package.name, signing='ad-hoc')))
s.write_sums(package, folder / 'build.json')
real, ask = sp.run, sp.check_output
def run(args, **kw):
    a = [str(x) for x in args]
    if a[0] == 'codesign' and '--sign' in a:
        a[a.index('--sign') + 1] = '-'; a.remove('--timestamp')
    elif a[0] in ('xcrun', 'spctl') or any(x.startswith('-R=') for x in a):
        print('PROBE stand-in:', a[:3]); return
    return real(a, **kw)
def check_output(args, **kw):
    if args[0] != 'xcrun': return ask(args, **kw)
    if args[2] == 'submit': return '{"id": "x"}'
    if args[2] == 'info': return '{"status": "Accepted"}'
    return json.dumps(dict(jobId='x', status='Accepted', sha256=s.digest(s.ROOT / 'dist/signed' / commit / 'upload.zip')))
sp.run, sp.check_output = run, check_output
s.main('Developer ID Application: Test Person (TESTTEAM01)', 'none')
out = s.ROOT / 'dist/signed' / commit / 'release'
real(['ditto', '-x', '-k', out / package.name, 'dist/final'], check=True)
real(['codesign', '-dv', 'dist/final/Molt.app'], check=True)
real(['shasum', '-a', '256', '-c', 'SHA256SUMS'], cwd=out, check=True)
print('PROBE', sp.check_output(['dist/final/Molt.app/Contents/MacOS/molt'], text=True).strip(), sorted(p.name for p in out.iterdir()))
