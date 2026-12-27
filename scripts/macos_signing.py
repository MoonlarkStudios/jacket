"""Developer ID signing and notarization for direct distribution on macOS."""

import base64
from contextlib import contextmanager
import json
import os
from pathlib import Path
import plistlib
import re
import secrets
import shlex
import subprocess
import tempfile
import uuid

SECRETS = ('APPLE_CERTIFICATE_BASE64', 'APPLE_CERTIFICATE_PASSWORD',
           'APPLE_API_KEY_BASE64', 'APPLE_API_KEY_ID', 'APPLE_API_ISSUER_ID', 'APPLE_TEAM_ID')
MAGICS = {bytes.fromhex(value) for value in (
    'feedface', 'feedfacf', 'cefaedfe', 'cffaedfe', 'cafebabe', 'bebafeca', 'cafebabf', 'bfbafeca')}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def credentials(required=True):
    # Consume step-scoped credentials before starting any child process.
    values = {key: os.environ.pop(key, '') for key in SECRETS}
    if not required:
        return None
    missing = [name for name, value in values.items() if not value]
    require(not missing, 'Missing Apple credentials: ' + ', '.join(missing))
    require(re.fullmatch('[A-Z0-9]{10}', values['APPLE_TEAM_ID']), 'Invalid Apple Team ID')
    require(re.fullmatch('[A-Z0-9]{10,}', values['APPLE_API_KEY_ID']), 'Invalid API key ID')
    uuid.UUID(values['APPLE_API_ISSUER_ID'])
    for name in ('APPLE_CERTIFICATE_BASE64', 'APPLE_API_KEY_BASE64'):
        values[name] = base64.b64decode(''.join(values[name].split()), validate=True)
        require(values[name], 'Empty Apple signing material')
    return values


def run(*args):
    result = subprocess.run(args, capture_output=True, text=True, stdin=subprocess.DEVNULL)
    if result.returncode:
        # Never include a security command or its arguments in an exception.
        detail = '' if args[0] == '/usr/bin/security' else result.stderr.strip()[:1500]
        raise RuntimeError(f'{Path(args[0]).name} {args[1]} failed ({result.returncode}) {detail}')
    return result.stdout + (result.stderr if args[0] == '/usr/bin/codesign' else '')


def security(*args):
    return run('/usr/bin/security', *args)


@contextmanager
def developer_id(values):
    """Import one identity in a throwaway keychain and restore the user's search list."""
    with tempfile.TemporaryDirectory() as folder:
        keychain = Path(folder) / 'signing.keychain-db'
        certificate = Path(folder) / 'signing.p12'
        certificate.write_bytes(values['APPLE_CERTIFICATE_BASE64'])
        password = secrets.token_urlsafe(32)
        previous = shlex.split(security('list-keychains', '-d', 'user'))
        security('create-keychain', '-p', password, keychain)
        try:
            security('set-keychain-settings', '-lut', '3600', keychain)
            security('unlock-keychain', '-p', password, keychain)
            security('import', certificate, '-P', values['APPLE_CERTIFICATE_PASSWORD'],
                     '-f', 'pkcs12', '-k', keychain, '-T', '/usr/bin/codesign')
            security('set-key-partition-list', '-S', 'apple-tool:,apple:', '-s', '-k', password, keychain)
            security('list-keychains', '-d', 'user', '-s', keychain, *previous)
            identities = security('find-identity', '-v', '-p', 'codesigning', keychain)
            team = values['APPLE_TEAM_ID']
            matches = re.findall(r'([A-F0-9]{40}) "Developer ID Application: [^"]+ \(' + team + r'\)"',
                                 identities)
            require(len(matches) == 1, 'Expected one valid Developer ID Application identity for this team')
            yield matches[0], keychain
        finally:
            try:
                security('list-keychains', '-d', 'user', '-s', *previous)
            finally:
                security('delete-keychain', keychain)


def inventory(app, identifier, executable):
    require(app.is_dir() and not app.is_symlink(), 'Expected a real application directory')
    for path in app.rglob('*'):
        if path.is_symlink():
            require(path.resolve(strict=True).is_relative_to(app.resolve()), 'External link in app')
    contents = app / 'Contents'
    info = plistlib.loads((contents / 'Info.plist').read_bytes())
    require(info.get('CFBundleIdentifier') == identifier and info.get('CFBundleExecutable') == executable,
            'Unexpected bundle ID or executable')
    main = contents / 'MacOS' / executable
    files = []
    for path in contents.rglob('*'):
        if path.is_symlink() or not path.is_file():
            continue
        with path.open('rb') as stream:
            if stream.read(4) in MAGICS:
                files.append(path)
    require(main in files, 'Missing native main executable')
    return main, sorted(files, key=lambda p: (-len(p.parts), str(p)))


def sign(app, main, files, identity, entitlements, refresh, local_helpers):
    options = ['--force']
    if identity:
        fingerprint, keychain = identity
        options += ['--sign', fingerprint, '--keychain', keychain, '--timestamp']
    else:
        options += ['--sign', '-', '--timestamp=none']
    hardened = [*options, '--options', 'runtime']
    for item in files:
        if item != main:
            item.chmod(item.stat().st_mode | 0o200)
            extra = ['--entitlements', entitlements[item]] if item in entitlements else []
            # Ad hoc signatures have no Team ID for same-team library validation.
            flags = options if not identity and item in local_helpers else hardened
            run('/usr/bin/codesign', *flags, *extra, item)
    refresh()
    run('/usr/bin/codesign', *hardened, app)


def verify(app, files, team, local_helpers):
    run('/usr/bin/codesign', '--verify', '--deep', '--strict', app)
    for path in files:
        run('/usr/bin/codesign', '--verify', '--strict', path)
        info = run('/usr/bin/codesign', '-dvvv', path)
        if team or path not in local_helpers:
            require(re.search(r'flags=0x[0-9a-f]+\([^)]*runtime', info),
                    f'Missing Hardened Runtime: {path.name}')
        if team:
            require(f'TeamIdentifier={team}' in info.splitlines()
                    and 'Authority=Developer ID Application:' in info and 'Timestamp=' in info,
                    f'Unexpected Developer ID signature: {path.name}')
        else:
            require('Signature=adhoc' in info, f'Unexpected rehearsal signature: {path.name}')


def zip_app(app, destination):
    run('/usr/bin/ditto', '-c', '-k', '--keepParent', '--norsrc', app, destination)


def notarize(app, values):
    with tempfile.TemporaryDirectory() as folder:
        archive = Path(folder) / 'submission.zip'
        zip_app(app, archive)
        api_key = Path(folder) / 'notary.p8'
        api_key.write_bytes(values['APPLE_API_KEY_BASE64'])
        auth = ['--key', api_key, '--key-id', values['APPLE_API_KEY_ID'],
                '--issuer', values['APPLE_API_ISSUER_ID']]
        result = json.loads(run('/usr/bin/xcrun', 'notarytool', 'submit', archive, *auth,
                                '--wait', '--timeout', '30m', '--output-format', 'json'))
        submission = str(uuid.UUID(result['id']))
        print(f'Apple submission {submission} returned {result.get("status")}', flush=True)
        if result.get('status') != 'Accepted':
            log = json.loads(run('/usr/bin/xcrun', 'notarytool', 'log', submission, *auth))
            for issue in (log.get('issues') or [])[:20]:
                print(issue.get('path'), issue.get('message'))
            raise ValueError('Apple did not accept this submission')
    run('/usr/bin/xcrun', 'stapler', 'staple', app)
    run('/usr/bin/xcrun', 'stapler', 'validate', app)


def assess(app):
    run('/usr/bin/xcrun', 'stapler', 'validate', app)
    run('/usr/bin/syspolicy_check', 'distribution', app)
    run('/usr/sbin/spctl', '--assess', '--type', 'execute', '--verbose=2', app)
