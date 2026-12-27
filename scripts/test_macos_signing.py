"""Offline regression checks for Apple signing, notarization and failure handling."""

import base64
import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import macos_signing as apple
import macos_release as release

TEAM = 'ABCD123456'
FINGERPRINT = 'B' * 40
SUBMISSION = 'a76969ca-87b4-42bc-821b-9302f642a757'


class AppleDistribution(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.app = self.root / release.APP
        binaries = self.app / 'Contents/MacOS'
        binaries.mkdir(parents=True)
        self.main = binaries / release.EXECUTABLE
        self.helper = binaries / 'helper'
        for path in (self.main, self.helper):
            path.write_bytes(bytes.fromhex('cffaedfe'))
        (binaries.parent / 'Info.plist').write_bytes(plistlib.dumps({
            'CFBundleIdentifier': release.IDENTIFIER, 'CFBundleExecutable': release.EXECUTABLE}))
        self.config = {'APPLE_TEAM_ID': TEAM, 'APPLE_CERTIFICATE_PASSWORD': 'example',
                       'APPLE_CERTIFICATE_BASE64': b'fixture', 'APPLE_API_KEY_BASE64': b'fixture',
                       'APPLE_API_KEY_ID': '1234567890', 'APPLE_API_ISSUER_ID': SUBMISSION}

    def test_no_credentials_never_falls_back_to_ad_hoc(self):
        result = subprocess.run([sys.executable, '-I', '-B', release.__file__, '--mode', 'developer-id',
                                 '--input', self.root, '--output', self.root / 'output'],
                                env={'PATH': '/usr/bin:/bin'}, capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('Missing Apple credentials', result.stderr)
        self.assertFalse((self.root / 'output').exists())

    def test_credentials_removed_from_child_environment(self):
        env = {name: base64.b64encode(value).decode() if isinstance(value, bytes) else value
               for name, value in self.config.items()}
        with patch.dict(os.environ, env):
            self.assertEqual(apple.credentials(), self.config)
            self.assertTrue(set(apple.SECRETS).isdisjoint(os.environ))

    def test_inventory_checks_bundle_and_rejects_external_links(self):
        main, files = apple.inventory(self.app, release.IDENTIFIER, release.EXECUTABLE)
        self.assertEqual(main, self.main)
        self.assertEqual(set(files), {self.main, self.helper})
        with self.assertRaisesRegex(ValueError, 'Unexpected bundle'):
            apple.inventory(self.app, 'wrong', release.EXECUTABLE)
        (self.app / 'link').symlink_to(self.root)
        with self.assertRaisesRegex(ValueError, 'External link'):
            apple.inventory(self.app, release.IDENTIFIER, release.EXECUTABLE)

    def test_keychain_cleanup_even_on_failure_and_wrong_team(self):
        for team in (TEAM, 'OTHER12345'):
            def security(action, *args):
                if action == 'list-keychains':
                    return '"/Users/test/Old Keychain"'
                if action == 'find-identity':
                    return f'1) {FINGERPRINT} "Developer ID Application: Example ({team})"'
                return ''

            with self.subTest(team=team), patch.object(apple, 'security', side_effect=security) as command:
                with self.assertRaisesRegex(ValueError, 'simulated' if team == TEAM else 'one valid'):
                    with apple.developer_id(self.config) as (fingerprint, keychain):
                        self.assertEqual(fingerprint, FINGERPRINT)
                        self.assertTrue(keychain.parent.is_dir())
                        raise ValueError('simulated signing failure')
                self.assertEqual(command.call_args_list[-2].args,
                                 ('list-keychains', '-d', 'user', '-s', '/Users/test/Old Keychain'))
                self.assertEqual(command.call_args.args[0], 'delete-keychain')
                self.assertFalse(command.call_args.args[-1].parent.exists())

    def test_production_signs_nested_code_before_app_with_runtime_and_timestamp(self):
        with patch.object(apple, 'run') as run:
            apple.sign(self.app, self.main, [self.main, self.helper], (FINGERPRINT, 'test.keychain'),
                       {self.helper: 'helper.entitlements'}, lambda: run('refresh'), {self.helper})
        nested, refreshed, outer = [call.args for call in run.call_args_list]
        self.assertEqual((nested[-1], refreshed, outer[-1]), (self.helper, ('refresh',), self.app))
        self.assertIn('--entitlements', nested)
        self.assertNotIn('--entitlements', outer)
        for args in (nested, outer):
            self.assertIn('--timestamp', args)
            self.assertIn('runtime', args)
            self.assertIn(FINGERPRINT, args)
            self.assertNotIn('--deep', args)

    def test_reject_missing_timestamp_and_wrong_team(self):
        details = 'flags=0x10000(runtime)\nAuthority=Developer ID Application: Example\n'
        for invalid in ('TeamIdentifier=' + TEAM, 'TeamIdentifier=OTHER12345\nTimestamp=now'):
            with patch.object(apple, 'run', return_value=details + invalid):
                with self.assertRaisesRegex(ValueError, 'Unexpected Developer ID'):
                    apple.verify(self.app, [self.helper], TEAM, {self.helper})

    def test_notary_rejection_stops_before_stapling(self):
        with patch.object(apple, 'run', side_effect=[
            '', json.dumps({'id': SUBMISSION, 'status': 'Invalid'}), '{"issues": []}'
        ]) as command:
            with self.assertRaisesRegex(ValueError, 'did not accept'):
                apple.notarize(self.app, self.config)
        self.assertEqual(command.call_args.args[1:4], ('notarytool', 'log', SUBMISSION))
        self.assertEqual(command.call_count, 3)

    def test_accepted_submission_staples_app_and_validates_download(self):
        with patch.object(apple, 'run', side_effect=[
            '', json.dumps({'id': SUBMISSION, 'status': 'Accepted'}), '', '', '', '', ''
        ]) as command:
            apple.notarize(self.app, self.config)
            apple.assess(self.app)
        calls = [call.args for call in command.call_args_list]
        self.assertIn('--wait', calls[1])
        self.assertEqual(calls[2][1:], ('stapler', 'staple', self.app))
        self.assertEqual(calls[3][1:], ('stapler', 'validate', self.app))
        self.assertEqual(calls[4][1:], ('stapler', 'validate', self.app))
        self.assertIn('distribution', calls[5])
        self.assertIn('--assess', calls[6])
        self.assertFalse(calls[1][calls[1].index('--key') + 1].exists())

    def test_gatekeeper_failure_does_not_publish_archive(self):
        source = self.root / 'input'
        source.mkdir()
        destination = self.root / 'output'

        def unpack(_source, work, _version):
            (work / release.APP).mkdir()
            return 'test.zip'

        with (patch.object(release, 'unpack', side_effect=unpack),
              patch.object(release, 'inspect', return_value=(self.main, [self.main])),
              patch.object(apple, 'run'), patch.object(apple, 'developer_id'),
              patch.object(release, 'sign_bundle'), patch.object(apple, 'verify'),
              patch.object(apple, 'notarize') as submit, patch.object(apple, 'zip_app'),
              patch.object(apple, 'assess', side_effect=RuntimeError('rejected')),
              patch.object(release, 'finish') as publish):
            with self.assertRaisesRegex(RuntimeError, 'rejected'):
                release.prepare(source, destination, self.config)
            submit.assert_called_once()
            publish.assert_not_called()
            self.assertFalse(destination.exists())

    def test_rejected_candidate_does_not_reach_the_keychain(self):
        with patch.object(apple, 'developer_id') as identity:
            with self.assertRaisesRegex(ValueError, 'inventory'):
                release.prepare(self.root, self.root.parent / (self.root.name + '-out'), self.config)
            identity.assert_not_called()


if __name__ == '__main__':
    unittest.main()
