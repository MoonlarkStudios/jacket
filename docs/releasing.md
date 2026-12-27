# Release Jacket for Linux

The workspace version in `Cargo.toml` drives the About screen, `jacket --version`,
package metadata, and the Git tag. Start with a release PR that updates that version,
all workspace entries in `Cargo.lock`, and the matching section in `CHANGELOG.md`.
Use `0.2.0-rc.1` for the first 0.2.0 release candidate and `0.2.0` for the stable release.
Increment the prerelease counter for a replacement candidate. Increment the patch
version for a fix after stable.

## Prepare acceptance

1. Keep the GitHub branch rules on `main` and restrict creation and updates of
   `v*` tags to release maintainers. Enable immutable releases.
2. Keep the `rpm-signing` Actions environment restricted to `v*` tags.
   Set `JACKET_SIGNING_SUBKEY` to the armored, passphrase-protected secret
   signing subkey export and `JACKET_SIGNING_PASSPHRASE` to its one-line
   passphrase. Keep primary recovery, revocation material and other apps'
   credentials outside Actions. Routine signing needs only these two
   environment secrets.
3. Require Native CI and review the Linux installer workflow before tagging.
   The installer workflow tests both packages on clean Ubuntu 24.04 and 26.04,
   Debian 13, and Fedora 44 and 45 containers. It also installs the published
   beta and checks replacement and profile preservation on Ubuntu 24.04 and
   Fedora 44.

## Stage and publish

1. After the release PR merges, create an annotated `v<version>` tag on that
   commit. The **Linux installers** workflow validates the tag and exact commit
   on `main`, builds the DEB, RPM and Flatpak bundle, and signs in an offline container.
   The RPM carries an embedded signature. The DEB, Flatpak and final
   `SHA256SUMS` have detached signatures. The manifest covers all packages,
   their signatures, public key, metadata and sources. A fresh container
   checks the exact Jacket subkey and the RPM before installer tests.
   Passing artifacts and their provenance go into an unpublished GitHub release.
2. Install those exact signed assets on clean Ubuntu and Fedora Workstation
   Wayland desktops. Record the package checksums, distro, session, and result.
   Launch from the app menu. Check the artwork and About version. Review a track,
   change the music root, save with the resolved artist/album/song rule, cancel
   Save As, and then complete a one-off save. Verify tags and artwork on disk.
   Preview an album with one track already in the library. Cancel while adding
   the remaining tracks, restart Jacket, and resume the save. Verify the existing
   audio is preserved and the finished album has its playlist and manifest.
   Verify the app can reopen a saved draft after upgrading. Verify one permitted
   public source separately on both desktops. Install the exact Flatpak bundle
   per user on Fedora Workstation and check launch, runtime discovery, and an
   export into Music or Downloads.
3. Review the [third-party notices](../THIRD_PARTY_NOTICES.md) and retain the
   matching application, Cargo dependencies, and audio-runtime source assets
   alongside the installers. Match the draft's assets to the tested manifest.
   Publish the draft once the acceptance record passes. The follow-up workflow
   checks immutable release identity, anonymous downloads, signatures,
   checksums and build provenance.

If acceptance fails, fix it on `main` and create a new prerelease or patch version.
Keep the published tag and its files immutable. If a draft upload was interrupted,
review the partial draft before deleting it and rerunning the same workflow.

## Signing maintenance

The [release key](../apps/jacket/packaging/moonlark-release.asc) and
[signing policy](../scripts/release_signing.py) identify the Moonlark primary
and Jacket subkey. To rehearse without any release credentials, run

```sh
docker build --platform linux/amd64 -t jacket-release-signer - < apps/jacket/packaging/linux/signing.Dockerfile
mise exec -- bash scripts/sign-release.sh test
```

Renew or replace the Jacket signing subkey before 27 December 2027.
Use the offline certification key and export only the selected subkey
with `gpg --armor --export-secret-subkeys 'FULL_SUBKEY_FINGERPRINT!'`.
Update the two environment secrets via secure input. Refresh the public
certificate in each project sharing the identity, then update the pinned
fingerprints and installation instructions as needed. Test with a fresh
prerelease tag. Previous releases retain their original keys and signatures.

## Portable candidates

Use the manual **Build native candidates** workflow to build the exact revision
on Apple Silicon macOS and x86_64 Linux. It runs the native quality gate, stages
the platform runtimes, checks package hashes and uploads the candidate archives
for review. A run on a matching `v*` release tag also produces
`jacket-native-signed-<runner>-<commit>` artifacts. Each contains a
detached archive signature, signed checksums and the public key.
With [Apple signing](macos-signing.md) enabled, the macOS archive is a ZIP
containing the stapled app. Other candidates remain tar archives.
Branch builds remain unsigned by OpenPGP. Use the
[verification instructions](linux-preview.md#install-jacket) to confirm the
key and manifest. Run `shasum -a 256 -c SHA256SUMS` on macOS or
`sha256sum -c SHA256SUMS` on Linux. Archive signatures are independent
of Apple Developer ID signing and notarization.

- [ ] Follow the platform guides to validate the candidate and the accompanying
  checksums. See [macOS packaging](packaging-macos.md) and
  [Linux packaging](linux-preview.md).
- [ ] Record desktop acceptance on the exact artifact for each advertised
  platform. Include clean-machine startup, identity/icon, native dialogs,
  keyboard access, resize, export, cancellation and recovery. See the
  [native qualification matrix](native-port.md#acceptance-record).
- [ ] Verify that the app discovers its bundled tools and can export using them
  on a machine without developer-installed audio tools.
- [ ] Review the bundled binary dependencies and notices. Include the exact
  corresponding source for distributed GPL/LGPL components, including applicable
  macOS runtime components. See the [third-party notices](../THIRD_PARTY_NOTICES.md).
- [ ] For public macOS distribution, request notarization and verify the
  final ZIP on a clean Mac. Test the bundled tools after extraction.
- [ ] Verify final release archive checksums after any signing or repackaging
  and publish the matching notices and source archives with the binaries.

Earlier releases retain their installer tooling and verification instructions
in their source tags.
