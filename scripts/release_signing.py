"""Jacket's OpenPGP release policy. Signing runs only in the offline Fedora job."""

from contextlib import contextmanager
import os
from pathlib import Path
import subprocess
import tempfile

from native_package import ROOT, digest

PUBLIC = ROOT / 'apps/jacket/packaging/moonlark-release.asc'
PRIMARY = 'D39D4CD381142661D766A868A9611E12AD2FC6C2'
SIGNER = '5647F0FDD471AF02EE89A87FB11DECE4370B64D7'
SUMS = 'SHA256SUMS'


def signed_files(names, packages):
    return {*names, PUBLIC.name, *(name + '.asc' for name in packages if not name.endswith('.rpm'))}


def manifest(directory, names):
    return ''.join(f'{digest(directory / name)}  {name}\n' for name in names).encode()


def gpg(*args, data=b''):
    return subprocess.check_output(
        ['gpg', '--no-options', '--batch', '--no-tty', '--pinentry-mode', 'loopback', *args],
        input=data, stderr=subprocess.DEVNULL)


@contextmanager
def keyring():
    with tempfile.TemporaryDirectory() as home:
        previous = os.environ.get('GNUPGHOME')
        os.environ['GNUPGHOME'] = home
        try:
            gpg('--import', PUBLIC)
            yield Path(home)
        finally:
            subprocess.run(['gpgconf', '--kill', 'gpg-agent'], check=False)
            if previous is None:
                del os.environ['GNUPGHOME']
            else:
                os.environ['GNUPGHOME'] = previous


def import_subkey(stream):
    password = stream.readline()
    key = stream.read()
    if not password.strip() or not key.startswith(b'-----BEGIN PGP PRIVATE KEY BLOCK-----'):
        raise ValueError('Missing Jacket signing credentials')
    gpg('--import', data=key)
    # The certification key must be a stub. No other private key may be present.
    usable = []
    available = False
    for line in gpg('--with-colons', '--list-secret-keys').decode().splitlines():
        fields = line.split(':')
        if fields[0] in ('sec', 'ssb'):
            available = fields[14] == '+'
        elif fields[0] == 'fpr' and available:
            usable.append(fields[9])
    if usable != [SIGNER]:
        raise ValueError('Expected only the Jacket signing subkey')
    return password


def sign(directory, names, packages, stream):
    with keyring():
        password = import_subkey(stream)

        def detach(name):
            gpg('--passphrase-fd', '0', '--local-user', SIGNER + '!', '--armor',
                '--detach-sign', directory / name, data=password)

        # The first detached signature unlocks this subkey in the disposable agent for rpmsign.
        for name in packages:
            if not name.endswith('.rpm'):
                detach(name)
        for name in packages:
            if name.endswith('.rpm'):
                subprocess.run(['rpmsign', '--define', '_openpgp_sign gpg', '--define',
                                '_openpgp_sign_id ' + SIGNER + '!', '--addsign', directory / name],
                               check=True, stdin=subprocess.DEVNULL, timeout=90)
        (directory / PUBLIC.name).write_bytes(PUBLIC.read_bytes())
        (directory / SUMS).write_bytes(manifest(directory, sorted(signed_files(names, packages))))
        detach(SUMS)


def verify_detached(path):
    status = gpg('--status-fd', '1', '--verify', str(path) + '.asc', path)
    valid = [line.split() for line in status.decode().splitlines()
             if line.startswith('[GNUPG:] VALIDSIG ')]
    if len(valid) != 1 or valid[0][2] != SIGNER or valid[0][-1] != PRIMARY:
        raise ValueError(f'Unexpected signing key for {path.name}')


def verify_rpm(path, home):
    # Exclude the other application's subkey from RPM's trust database.
    keyfile = home / 'rpm-key.asc'
    keyfile.write_bytes(gpg('--armor', '--export-filter', f'drop-subkey=fpr != {SIGNER}',
                            '--export', PRIMARY))
    rpmkeys = ['rpmkeys', '--dbpath', home / 'rpmdb']
    subprocess.run([*rpmkeys, '--import', keyfile], check=True)
    subprocess.run([*rpmkeys, '--define', '_pkgverify_level all', '--checksig', path], check=True)


def verify(directory, packages, check_rpm):
    if (directory / PUBLIC.name).read_bytes() != PUBLIC.read_bytes():
        raise ValueError('Release public key differs from the pinned Moonlark key')
    with keyring() as home:
        verify_detached(directory / SUMS)
        for name in packages:
            if not name.endswith('.rpm'):
                verify_detached(directory / name)
            elif check_rpm:
                verify_rpm(directory / name, home)


if __name__ == '__main__':
    print(f'Moonlark Studios Release Signing primary `{PRIMARY}` and Jacket signing subkey `{SIGNER}`.')
