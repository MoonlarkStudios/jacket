"""Exercise the release policy with a disposable certification key and two signing subkeys."""

import io
import json
from pathlib import Path
import secrets
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import native_installers as installers
import release_signing as signing
from native_package import digest


class ReleaseSigning(unittest.TestCase):
    version = '0.2.0-rc.1'

    @classmethod
    def setUpClass(cls):
        cls.work = Path(cls.enterClassContext(tempfile.TemporaryDirectory()))
        cls.password = secrets.token_hex(24).encode() + b'\n'
        public = cls.work / signing.PUBLIC.name
        uid = 'Disposable release test'

        def protected(*args):
            return signing.gpg('--passphrase-fd', '0', *args, data=cls.password)

        def fingerprints():
            return [line.split(':')[9] for line in signing.gpg('--with-colons', '-k', uid)
                    .decode().splitlines() if line.startswith('fpr:')]

        with signing.keyring():
            protected('--quick-generate-key', uid, 'rsa2048', 'cert', '1d')
            primary, = fingerprints()
            for _ in range(2):
                protected('--quick-add-key', primary, 'rsa2048', 'sign', '1d')
            _, signer, cls.sibling = fingerprints()
            public.write_bytes(signing.gpg('--armor', '--export', primary))
            cls.full = protected('--armor', '--export-secret-keys', primary)
            cls.key = protected('--armor', '--export-secret-subkeys', signer + '!')
            cls.other = protected('--armor', '--export-secret-subkeys', cls.sibling + '!')
        cls.enterClassContext(patch.multiple(signing, PUBLIC=public, PRIMARY=primary, SIGNER=signer))

    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def test_reject_full_key_and_sibling(self):
        for key in (self.full, self.other):
            with signing.keyring(), self.assertRaisesRegex(ValueError, 'only the Jacket'):
                signing.import_subkey(io.BytesIO(self.password + key))

    def test_installer_rpm_and_detached_signatures(self):
        spec = self.work / 'fixture.spec'
        spec.write_text("""Name: jacket
Version: 0.2.0
Release: 0.rc.1
License: MIT
Summary: Signing test fixture
%description
Disposable RPM
%install
mkdir -p %{buildroot}/usr/share/jacket
echo fixture > %{buildroot}/usr/share/jacket/test
%files
/usr/share/jacket/test
""")
        subprocess.run(['rpmbuild', '--quiet', '-bb', '--define', '_tmppath /tmp',
                        '--define', f'_topdir {self.work}', spec], check=True)
        names, packages = installers.release_files(self.version)
        for name in names:
            (self.folder / name).write_text('fixture')
        lock = self.folder / 'runtime-build-info.json'
        with tarfile.open(self.folder / f'jacket-{self.version}-source.tar.gz', 'w:gz',
                          pax_headers={'comment': 'candidate'}) as source:
            source.add(lock, 'jacket-source/Cargo.lock')
        (self.folder / 'build.json').write_text(json.dumps({
            'version': self.version, 'commit': 'candidate', 'target': 'x86_64-unknown-linux-gnu',
            'cargoLockSha256': digest(lock),
        }))
        rpm, = (self.work / 'RPMS').rglob('*.rpm')
        rpm = rpm.replace(self.folder / rpm.name)
        before = digest(rpm)
        installers.verify_assets(self.folder, self.version, 'candidate', seal=True)
        installers.verify_assets(self.folder, self.version, 'candidate')
        signing.sign(self.folder, names, packages, io.BytesIO(self.password + self.key))
        self.assertNotEqual(before, digest(rpm))
        installers.verify_assets(self.folder, self.version, 'candidate', signed=True, check_rpm=True)
        with signing.keyring() as home, patch.object(signing, 'SIGNER', self.sibling):
            with self.assertRaises(subprocess.CalledProcessError):
                signing.verify_rpm(rpm, home)
        (self.folder / 'SHA256SUMS.asc').unlink()
        with self.assertRaisesRegex(ValueError, 'Asset set'):
            installers.verify_assets(self.folder, self.version, 'candidate', signed=True)

    def test_portable_archives_and_tampering(self):
        for platform in ('macos', 'macos-zip', 'linux'):
            with self.subTest(platform=platform):
                folder = self.folder / platform
                folder.mkdir()
                names, packages = installers.release_files(self.version, platform)
                for name in names:
                    (folder / name).write_text(name)
                sums = folder / 'SHA256SUMS'
                sums.write_bytes(signing.manifest(folder, names))
                installers.verify_assets(folder, self.version, portable=platform)
                signing.sign(folder, names, packages, io.BytesIO(self.password + self.key))
                installers.verify_assets(folder, self.version, portable=platform, signed=True)
                with patch.object(signing, 'SIGNER', self.sibling):
                    with self.assertRaisesRegex(ValueError, 'Unexpected signing key'):
                        installers.verify_assets(folder, self.version, portable=platform, signed=True)
                (folder / packages[0]).write_text('changed')
                with self.assertRaisesRegex(ValueError, 'checksums'):
                    installers.verify_assets(folder, self.version, portable=platform, signed=True)
                sums.write_bytes(signing.manifest(folder, sorted(signing.signed_files(names, packages))))
                with self.assertRaises(subprocess.CalledProcessError):
                    installers.verify_assets(folder, self.version, portable=platform, signed=True)


if __name__ == '__main__':
    unittest.main()
