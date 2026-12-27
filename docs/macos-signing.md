# macOS signing and notarization

Jacket ships outside the Mac App Store as an Apple Silicon application
with bundle ID `com.moonlarkstudios.jacket`. The first build is ad hoc signed. The optional
Developer ID step runs on a fresh macOS runner and uses a separate copy.
OpenPGP signing happens after Apple processing.

## Rehearse without an Apple account

On an Apple Silicon Mac with the project dependencies installed, start with
a clean output directory. Run the first command once to build a candidate.

```sh
mise run package:mac
mise run macos:rehearse
```

The rehearsal checks the candidate hashes, signs a temporary copy, extracts
the final ZIP, verifies its nested signatures and exercises the bundled
tools. It leaves the original intact and writes under
`target/macos-distribution/rehearsal`. Move any previous output before running
the task again. This mode makes no submission to Apple.

Ad hoc signatures lack a Team ID for validating bundled libraries.
The rehearsal uses standard ad hoc signing for Python, FFmpeg and FFprobe.
Only Node gets the JIT entitlement. The packaging step checks the original
runtime manifest, refreshes the signed file hashes before sealing Jacket.app,
then tests the relocated tools, Python extensions, codecs and catalog launcher.
The Developer ID path requires Hardened Runtime and a secure timestamp for
every native code file, including these helpers. A successful rehearsal
cannot prove Apple acceptance or Gatekeeper approval.

## Configure after enrollment

1. Obtain a [Developer ID Application certificate](https://developer.apple.com/help/account/certificates/create-developer-id-certificates)
   and export that certificate and its private key in an encrypted PKCS#12
   file. Use a dedicated [App Store Connect team API key](https://developer.apple.com/help/app-store-connect/get-started/app-store-connect-api/)
   authorized for notarization. Back up both credentials securely.
2. Configure a GitHub Actions environment named `macos-signing` restricted
   to release tags matching `v*`. Keep release tag creation restricted to maintainers.
3. Set these values in that environment. Base64 is only an encoding.
   Keep credentials out of commits, logs and artifacts.

| Name | Storage | Value |
| --- | --- | --- |
| `APPLE_CERTIFICATE_BASE64` | Secret | Base64 of the encrypted .p12 including the private key |
| `APPLE_CERTIFICATE_PASSWORD` | Secret | Passphrase for the .p12 |
| `APPLE_API_KEY_BASE64` | Secret | Base64 of the original team API .p8 file |
| `APPLE_API_KEY_ID` | Variable | Key ID of that team key |
| `APPLE_API_ISSUER_ID` | Variable | App Store Connect issuer UUID |
| `APPLE_TEAM_ID` | Variable | Ten-character Developer ID team identifier |

## First production run

Run **Build native candidates** manually on a new matching `v*` release tag whose
commit is on the default branch.
Select **Sign with Developer ID and submit to Apple**. Once verified,
set the **repository** variable `MACOS_NOTARIZE` to `true` to require this
step on future eligible manual runs. Before activation, leaving the input
unchecked preserves the ad hoc path. A requested signing run stops on
missing credentials, signing failure, rejection, timeout or failed checks.
It cannot substitute the original candidate for the requested ZIP.

The workflow imports the identity in a temporary keychain, signs nested
code before the app, verifies the team and removes the keychain. It submits
a ZIP with `notarytool`, requires an Accepted result, staples the ticket
to Jacket.app and builds a new ZIP. It checks the extracted app with
`codesign`, `stapler validate`, `syspolicy_check` and `spctl`.
See [Apple's notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow).

Download `jacket-native-signed-macos-26-<commit>`
for distribution. Verify the OpenPGP signature and hashes, extract the
ZIP in Finder and test launch and normal operations on a clean Mac.
The initial candidate is for diagnostics only.

For a manual production run on a dedicated Mac, supply the same six
environment values securely for one process and run `mise run macos:notarize`.
This sends the candidate to Apple and creates `target/macos-distribution/notarized`.
This task finishes before OpenPGP signing. Routine CI requires no local Mac.
