"""Sign and notarize the macOS package for a release. Only the publisher runs this, on their own Mac.

It takes the package that scripts/package.py built from the current clean commit, signs it with the
certificate in the login keychain and waits for Apple. The result goes to dist/signed. Nothing is
uploaded except the copy that Apple checks, and nothing is published. If it is interrupted while Apple
is checking, run the same command again: it continues with the same submission.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess as sp
import tempfile
import tomllib

from package import ROOT, digest, output
import signed_package

TARGET = 'aarch64-apple-darwin'


def require(condition, message):
    if not condition:
        raise SystemExit('Stopped: ' + message)


def team_of(identity):
    match = re.fullmatch(r'Developer ID Application: .+ \(([A-Z0-9]{10})\)', identity)
    require(match, 'the identity must read "Developer ID Application: NAME (TEAM)"')
    return match[1]


def write_sums(package, manifest):
    text = ''.join(f'{digest(p)}  {p.name}\n' for p in (package, manifest))
    package.with_name('SHA256SUMS').write_text(text, newline='\n')


def development(folder):
    """Accept only the unchanged development package of the current clean commit."""
    require((folder / 'build.json').is_file(), 'run python3 scripts/package.py first')
    info = json.loads((folder / 'build.json').read_text())
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['package']['version']
    package = folder / f'molt-v{version}-{TARGET}.zip'
    require(not output('git', 'status', '--porcelain'), 'the working tree has changes')
    require(info['dirty'] is False and info['commit'] == output('git', 'rev-parse', 'HEAD'),
            'the package is not from this commit. Run python3 scripts/package.py again')
    require(info['signing'] == 'ad-hoc' and info['target'] == TARGET and info['version'] == version
            and info['package'] == package.name, 'this is not the development package')
    expected = ''.join(f'{digest(p)}  {p.name}\n' for p in (package, folder / 'build.json'))
    require((folder / 'SHA256SUMS').read_bytes() == expected.encode(), 'the package changed after it was built')
    return package, info


def notary(action, *args, profile):
    reply = sp.check_output(['xcrun', 'notarytool', action, *args, '--keychain-profile', profile,
                             '--output-format', 'json'], text=True)
    try:
        reply = json.loads(reply)
        require(isinstance(reply, dict), f'unexpected reply to notarytool {action}')
        return reply
    except json.JSONDecodeError:
        raise SystemExit(f'Stopped: unexpected reply to notarytool {action}') from None


def submit(package, info, work, identity, profile):
    upload = work / 'upload.zip'
    with tempfile.TemporaryDirectory(dir=work) as temp:
        app = Path(temp) / 'Molt.app'
        sp.run(['ditto', '-x', '-k', package, temp], check=True)
        sp.run(['codesign', '--force', '--options', 'runtime', '--timestamp', '--sign', identity, app], check=True)
        sp.run(['codesign', '--verify', '--strict', '--deep', app], check=True)
        upload.unlink(missing_ok=True)
        sp.run(['ditto', '-c', '-k', '--keepParent', app, upload], check=True)
    reply = notary('submit', upload, profile=profile)
    require(isinstance(reply.get('id'), str) and reply['id'], 'Apple returned no submission number')
    record = {'id': reply['id'], 'sha256': digest(upload), 'identity': identity, 'build': info}
    (work / 'submission.json').write_text(json.dumps(record, indent=2) + '\n')
    return record


def accepted(work, record, profile):
    number = record['id']
    print('Waiting for Apple. This can take from minutes to hours:', number, flush=True)
    # Its exit status is not the answer: ask for the status and the log below.
    sp.run(['xcrun', 'notarytool', 'wait', number, '--keychain-profile', profile, '--no-progress'])
    status = notary('info', number, profile=profile).get('status')
    require(status != 'In Progress', 'Apple is still checking. Run the same command again later')
    log = json.loads(sp.check_output(['xcrun', 'notarytool', 'log', number, '--keychain-profile', profile], text=True))
    if status != 'Accepted':
        (work / f'rejected-{number}.json').write_text(json.dumps(log, indent=2) + '\n')
        (work / 'submission.json').unlink()  # The next run submits again.
        raise SystemExit(f'Stopped: Apple answered {status}: {log.get("statusSummary")} '
                         f'(code {log.get("statusCode")}). Nothing was released.')
    require(log.get('status') == 'Accepted' and log.get('jobId') == number
            and str(log.get('sha256')).lower() == record['sha256'] == digest(work / 'upload.zip'),
            'Apple accepted another file than this one')


def finish(work, info, team, dest):
    with tempfile.TemporaryDirectory(dir=work) as temp:
        temp = Path(temp)
        app = temp / 'Molt.app'
        sp.run(['ditto', '-x', '-k', work / 'upload.zip', temp], check=True)
        sp.run(['xcrun', 'stapler', 'staple', app], check=True)
        signed_package.developer_id(app, team)
        out = temp / 'release'
        out.mkdir()
        package = out / info['package']
        sp.run(['ditto', '-c', '-k', '--keepParent', app, package], check=True)
        binary = Path('Contents/MacOS/molt')
        manifest = out / 'build.json'
        manifest.write_text(json.dumps(dict(info, signing='developer-id', executable_sha256=digest(app / binary)),
                                       indent=2) + '\n', encoding='utf-8')
        write_sums(package, manifest)
        # Check what people will extract, not only the app that went in.
        sp.run(['ditto', '-x', '-k', package, temp / 'check'], check=True)
        signed_package.developer_id(temp / 'check/Molt.app', team)
        require(digest(temp / 'check/Molt.app' / binary) == digest(app / binary), 'the package changed the app')
        out.rename(dest)


def main(identity, profile):
    team = team_of(identity)
    package, info = development(ROOT / 'dist' / TARGET)
    work = ROOT / 'dist/signed' / info['commit']
    dest = work / 'release'
    require(not dest.exists(), f'{dest} already holds the signed package')
    work.mkdir(parents=True, exist_ok=True)
    saved = work / 'submission.json'
    record = json.loads(saved.read_text()) if saved.exists() else submit(package, info, work, identity, profile)
    require(record['identity'] == identity, 'the waiting submission used another identity')
    accepted(work, record, profile)
    finish(work, record['build'], team, dest)
    print('Signed, notarized and checked:', dest)
    print('SHA-256 of SHA256SUMS, for the signed-smoke run:', digest(dest / 'SHA256SUMS'))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--identity', required=True, help='"Developer ID Application: NAME (TEAM)"')
    parser.add_argument('--profile', required=True, help='name of the saved notarytool keychain profile')
    main(**vars(parser.parse_args()))
