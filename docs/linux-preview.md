# Linux packaging

## Install Jacket

For published releases up to and including
[beta.5](https://github.com/MoonlarkStudios/jacket/blob/v0.1.0-beta.5/docs/linux-preview.md),
follow the instructions at that release's tag. Those RPMs use the original Jacket key.

For a Moonlark-signed release, download one x86-64 package, `moonlark-release.asc`,
`SHA256SUMS` and `SHA256SUMS.asc` from the same
[GitHub release](https://github.com/MoonlarkStudios/jacket/releases).
Use an empty directory. Inspect the key with GnuPG before importing it.

```sh
gpg --show-keys --with-subkey-fingerprint moonlark-release.asc
```

Confirm the Moonlark primary fingerprint through a separate trusted channel.

- Moonlark Studios Release Signing primary key
  `D39D 4CD3 8114 2661 D766  A868 A961 1E12 AD2F C6C2`
- Jacket signing subkey
  `5647 F0FD D471 AF02 EE89  A87F B11D ECE4 370B 64D7`

```sh
gpg --import moonlark-release.asc
gpg --verify SHA256SUMS.asc SHA256SUMS
```

Require a good signature from the Jacket subkey above. Then run the checksum
check and confirm that your chosen package is listed with an `OK` result.
Stop if a fingerprint, signature or checksum fails.

```sh
sha256sum --ignore-missing -c SHA256SUMS
```

The DEB and Flatpak each have a separate signature as well. Download the
matching `.asc` and run the appropriate command to verify the package directly.

```sh
gpg --verify ./jacket_*.deb.asc ./jacket_*.deb
gpg --verify ./jacket-*.flatpak.asc ./jacket-*.flatpak
```

On an x86-64 desktop with Flatpak, download the `.flatpak` bundle. Open it in
your software center if it supports Flatpak bundles, or install it for your user.
Flatpak can fetch the Freedesktop runtime from Flathub when needed.

```sh
flatpak install --user ./jacket-*-x86_64.flatpak
```

The Flatpak can write exports to your Music and Downloads folders. It uses its
own Jacket profile, and browser profiles outside the sandbox are unavailable.
To update, download a newer bundle and install it over the previous version.

```sh
flatpak install --user --reinstall ./jacket-*-x86_64.flatpak
```

On Ubuntu or Debian, use the DEB.

```sh
sudo apt install ./jacket_*.deb
```

On Fedora Workstation, import the verified key and check the embedded RPM signature.

```sh
sudo rpmkeys --import moonlark-release.asc &&
  rpmkeys --checksig ./jacket-*.rpm &&
  sudo dnf install --setopt=localpkg_gpgcheck=1 ./jacket-*.rpm
```

Open Jacket from the app menu. The installer provides FFmpeg, ffprobe, Node,
and yt-dlp. Install a newer app version the same way to upgrade in place.

## Build Linux candidates

Stage the app, media tools, and matching sources on x86-64 Ubuntu 24.04. The
build needs the native prerequisites below, plus `dpkg-dev`. Use a fresh
output directory for each build.

```sh
mise run installers:stage
mise run installers:deb
mise run installers:flatpak
```

Flatpak assembly uses `flatpak` and the Freedesktop 26.08 Platform and SDK.

Run the RPM assembly task on x86-64 Fedora with `rpm-build` installed, using
the same checkout and staged `target/linux-installers` directory.

```sh
mise run installers:rpm
mise run installers:seal
mise run installers:verify
```

Files for acceptance are under `target/linux-installers/assets`. The
[release checklist](releasing.md) covers signing, desktop acceptance, and
publication.

## Portable candidate

Build portable Jacket candidates on x86_64 Ubuntu 24.04, the CI baseline.
Install the native prerequisites in the [contribution guide](../CONTRIBUTING.md)
and the audio build tools `nasm`, `autoconf`, `automake` and `libtool`.

```sh
mise run package:linux
cd target/native-candidates
sha256sum -c SHA256SUMS
./jacket-linux/bin/jacket
```

Jacket needs a graphical X11 or Wayland session and working display drivers.
The portable bundle uses system Python 3, CA certificates, base C/C++ libraries,
and Zenity for the folder chooser and Save As. Install the included desktop entry and icon into their standard
locations or set absolute executable and icon paths before using the entry.

The native runtime staging script builds from the inputs and SHA-256 values in
[`scripts/linux-runtime.lock.json`](../scripts/linux-runtime.lock.json).
It places the runtime and its corresponding-source archive under
`target/native-runtime/linux/`. The package copies the audio tools to
`jacket-linux/resources/audio-tools/` and puts the matching
`jacket-linux-runtime-sources.tar.gz` beside the candidate archive. Keep it
with the application and dependency source archives and the checksum file.
