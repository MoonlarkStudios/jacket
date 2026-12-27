"""Prepare a verified macOS distribution from the versioned candidate on a macOS runner."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import macos_signing as apple
from native_package import check_catalog_launcher, verify_catalog_runtime, verify_runtime


def checksum(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def manifest(directory, names):
    return ''.join(f'{checksum(directory / name)}  {name}\n' for name in names).encode()


APP = 'Jacket.app'
IDENTIFIER = 'com.moonlarkstudios.jacket'
EXECUTABLE = 'jacket'
NODE = Path('Contents/Resources/audio-tools/bin/node')


def companions(version):
    return [f'jacket-{version}-native-source.tar.gz', 'jacket-native-dependency-sources.tar.gz']


def unpack(source, work, version):
    archive = f'jacket-{version}-native-macos.tar.gz'
    sources, dependencies = companions(version)
    names = [sources, archive, dependencies]
    apple.require({file.name for file in source.iterdir()} - {APP} == {*names, 'SHA256SUMS'},
                  'Unexpected native candidate inventory')
    apple.require((source / 'SHA256SUMS').read_bytes() == manifest(source, names),
                  'Native candidate checksum mismatch')
    with tarfile.open(source / archive, 'r:gz') as bundle:
        bundle.extractall(work, filter='data')
    return f'jacket-{version}-native-macos.zip'


def validate(app, files):
    info = plistlib.loads((app / 'Contents/Info.plist').read_bytes())
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']['package']['version']
    apple.require(info.get('CFBundleShortVersionString') == version.split('-')[0],
                  'Unexpected Jacket version')
    resources = app / 'Contents/Resources'
    audio = verify_runtime(resources / 'audio-tools')
    verify_catalog_runtime(resources / 'catalog-tools', 'macos')
    required = {audio / 'bin' / name for name in ('node', 'python', 'ffmpeg', 'ffprobe')}
    apple.require(required.issubset(files), 'Missing native Jacket helper')
    apple.require(all(path.is_relative_to(audio) or path == app / 'Contents/MacOS' / EXECUTABLE
                      for path in files), 'Unexpected native code outside the staged runtime')


def local_helpers(app):
    return {app / 'Contents/Resources/audio-tools/bin' / name for name in ('python', 'ffmpeg', 'ffprobe')}


def sign_bundle(app, main, files, identity):
    audio = app / 'Contents/Resources/audio-tools'
    metadata = audio / 'manifest.json'
    runtime = json.loads(metadata.read_bytes())

    def refresh():
        # Validate the original manifest before signing. Rehash only the code we just signed.
        changed = {file.resolve() for file in files if file.is_relative_to(audio)}
        for relative in runtime['files']:
            path = audio / relative
            if path.resolve() in changed:
                runtime['files'][relative] = checksum(path)
        metadata.write_text(json.dumps(runtime, indent=2) + '\n')
        verify_runtime(audio)

    entitlements = ROOT / 'apps/jacket/packaging/macos/node.entitlements'
    apple.sign(app, main, files, identity, {app / NODE: entitlements}, refresh, local_helpers(app))


def smoke(app, work):
    resources = app / 'Contents/Resources'
    # The codec test writes a temporary file. Exercise a copy outside the sealed bundle.
    audio = work / 'Relocated Audio Tools'
    shutil.copytree(resources / 'audio-tools', audio, symlinks=True)
    subprocess.run([sys.executable, '-B', ROOT / 'scripts/stage-macos-tools.py',
                    '--validate', audio], check=True)
    check_catalog_launcher(resources / 'catalog-tools')


def finish(source, destination, name):
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']['package']['version']
    sources, dependencies = companions(version)
    for item in (sources, dependencies):
        shutil.copyfile(source / item, destination / item)
        apple.require(checksum(source / item) == checksum(destination / item), 'Source archive changed')
    (destination / 'SHA256SUMS').write_bytes(manifest(destination, [sources, name, dependencies]))


def inspect(app):
    main, files = apple.inventory(app, IDENTIFIER, EXECUTABLE)
    validate(app, files)
    return main, files


def prepare(source, destination, values):
    apple.require(not destination.exists(), 'Use a new output directory')
    apple.require(all(not p.is_symlink() for p in source.iterdir()), 'Unexpected candidate link')
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']['package']['version']
    team = values['APPLE_TEAM_ID'] if values is not None else None
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as temp:
        work = Path(temp).resolve()
        unpacked = work / 'candidate'
        unpacked.mkdir()
        name = unpack(source, unpacked, version)
        app = unpacked / APP
        apple.require(list(unpacked.iterdir()) == [app], 'Expected a single application')
        main, files = inspect(app)
        apple.run('/usr/bin/codesign', '--verify', '--deep', '--strict', app)
        if values is not None:
            with apple.developer_id(values) as identity:
                sign_bundle(app, main, files, identity)
        else:
            sign_bundle(app, main, files, None)
        apple.verify(app, files, team, local_helpers(app))
        if values is not None:
            apple.notarize(app, values)
        output = work / 'output'
        output.mkdir()
        archive = output / name
        apple.zip_app(app, archive)
        extracted = work / 'Final archive'
        apple.run('/usr/bin/ditto', '-x', '-k', archive, extracted)
        copy = extracted / APP
        _, packaged = inspect(copy)
        apple.verify(copy, packaged, team, local_helpers(copy))
        if values is not None:
            apple.assess(copy)
        smoke(copy, work)
        apple.run('/usr/bin/codesign', '--verify', '--deep', '--strict', copy)
        finish(source, output, name)
        output.rename(destination)
    print(f'Verified {len(files)} native files. Created {destination / name}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--input', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--mode', choices=('adhoc', 'developer-id'), required=True)
    args = parser.parse_args()
    try:
        os.umask(0o077)
        credentials = apple.credentials(required=args.mode == 'developer-id')
        prepare(args.input.resolve(), args.output.absolute(), credentials)
    except (OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f'macOS distribution failed: {error}\n')
