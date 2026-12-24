# SPDX-License-Identifier: MIT
"""Assemble only frozen public build inputs; reuse cargo-about's full notices."""
import hashlib
import io
import json
import pathlib
import re
import sys
import tarfile

archive, notices, destination, commit = sys.argv[1:]
root = pathlib.Path(destination)
root.mkdir()
# W14's complete production core boundary; never admit core/ recursively.
core_prefixes = tuple('core/crates/' + name + '/' for name in (
    'meguri-model', 'meguri-sched', 'meguri-storage', 'meguri-search',
    'meguri-template', 'meguri-text',
))
fixed = {
    'server/Dockerfile', 'server/Dockerfile.dockerignore', 'server/Cargo.toml',
    'server/Cargo.lock', 'server/rust-toolchain.toml', 'server/build.rs',
    'server/LICENSE', 'server/NOTICE', 'server/about.toml',
    'server/web/card-frame.html',
    'server/examples/package-native-smoke.rs', 'server/tools/package-smoke.mjs',
    'core/Cargo.toml', 'core/rust-toolchain.toml',
    'specs/render/unicode-data-LICENSE.txt',
}
fixed.update(prefix + 'Cargo.toml' for prefix in core_prefixes)
# The web pin file enumerates the approved app-owned inputs, never app/ as a
# recursive source boundary. Verify every byte before freezing the context.
card_pin_path = 'server/web/scripts/card-runtime-inputs.json'
fixed.add(card_pin_path)
with tarfile.open(archive) as source:
    try:
        card_pin_member = source.getmember(card_pin_path)
    except KeyError:
        raise ValueError('Missing fixed build inputs') from None
    if not card_pin_member.isfile():
        raise ValueError('Invalid card input pins')
    card_pins = json.load(source.extractfile(card_pin_member))['inputs']
card_root = 'app/Packages/MeguriKit/Sources/CardRendering/Resources/CardRuntime/'
for pin in card_pins:
    name = pin['path']
    if not (name in {card_root + 'runtime.js', 'specs/licenses/jquery-3.7.1-LICENSE.txt'}
            or re.fullmatch(re.escape(card_root) + r'vendor/(?:jquery-3\.7\.1\.min\.js|mathjax/(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_.-]+)', name)):
        raise ValueError('Invalid card input path')
    fixed.add(name)
card_by_path = {pin['path']: pin for pin in card_pins}
if len(card_by_path) != len(card_pins):
    raise ValueError('Duplicate card input pin')
prefixes = ('server/src/', 'server/web/') + core_prefixes
forbidden = {'.git', '.agents', '.config', 'refs', 'oracle', 'local-data', 'node_modules',
             'target', 'dist', '.test-build', 'playwright-report', 'test-results'}
# Existing hidden-file exclusions also apply. These recognizable nonhidden
# credential/key names must not enter the recursive public source trees.
credential_names = {'id_rsa', 'id_dsa', 'id_ecdsa', 'id_ed25519', 'identity',
                    'credentials', 'credentials.json', 'credentials.toml',
                    'credentials.yaml', 'credentials.yml', 'key.pem',
                    'private-key.pem', 'private_key.pem', 'privkey.pem'}
key_suffixes = {'.key', '.p12', '.pfx', '.jks', '.keystore'}
private_key = re.compile(rb'-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----')
inputs = []
covered = io.BytesIO()
with tarfile.open(archive) as source, tarfile.open(fileobj=covered, mode='w') as mpl:
    for item in source:
        path = pathlib.PurePosixPath(item.name)
        if item.isdir():
            continue
        if (not item.isfile() or path.is_absolute() or '..' in path.parts
                or forbidden.intersection(path.parts)
                or any(part.lower() in credential_names for part in path.parts)
                or path.suffix.lower() in key_suffixes
                or (any(part.startswith('.') for part in path.parts) and item.name != 'server/web/.gitignore')
                or not (item.name in fixed or item.name.startswith(prefixes))):
            raise ValueError('Forbidden build-context input: ' + item.name)
        data = source.extractfile(item).read()
        if private_key.search(data):
            raise ValueError('Forbidden build-context input: ' + item.name)
        if item.name in card_by_path:
            pin = card_by_path[item.name]
            if len(data) != pin['bytes'] or hashlib.sha256(data).hexdigest() != pin['sha256']:
                raise ValueError('Card input differs from pin: ' + item.name)
        output = root / item.name
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_bytes(data)
        inputs.append(dict(path=item.name, bytes=len(data), sha256=hashlib.sha256(data).hexdigest()))
        if item.name.startswith(core_prefixes) or item.name in {
                'core/Cargo.toml', 'core/rust-toolchain.toml', 'specs/render/unicode-data-LICENSE.txt'}:
            mpl.addfile(item, io.BytesIO(data))
if not fixed.issubset({row['path'] for row in inputs}):
    raise ValueError('Missing fixed build inputs')
for pin in ('core/rust-toolchain.toml', 'server/rust-toolchain.toml'):
    if not re.search(r'channel\s*=\s*"1\.99\.0"', (root / pin).read_text()):
        raise ValueError('Docker Rust pin differs from workspace')
about = (root / 'server/about.toml').read_text()
accepted = json.loads(re.search(r'accepted\s*=\s*(\[[^\]]+\])', about).group(1))
notice_bytes = pathlib.Path(notices).read_bytes()
licenses = json.loads(notice_bytes)['licenses']
if not licenses:
    raise ValueError('Missing Cargo license inventory')
for license in licenses:
    # Mirror the crate-only CDLA allowance without expanding global acceptance.
    certificate_data_license = (
        license['id'] == 'CDLA-Permissive-2.0'
        and len(license.get('used_by') or []) == 1
        and tuple(license['used_by'][0]['crate'].get(key)
                  for key in ('name', 'version', 'source')) == (
            'webpki-root-certs', '1.0.12',
            'registry+https://github.com/rust-lang/crates.io-index')
    )
    if ((license['id'] not in accepted and not certificate_data_license)
            or not license.get('text', '').strip() or not license.get('used_by')):
        raise ValueError('Missing or unapproved Cargo license')
(root / 'rust-notices.json').write_bytes(notice_bytes)
(root / 'covered-source.tar').write_bytes(covered.getvalue())
manifest = dict(source_commit=commit, features=[], profile='release',
                source_archive_sha256=hashlib.sha256(pathlib.Path(archive).read_bytes()).hexdigest(),
                rust_notices_sha256=hashlib.sha256(notice_bytes).hexdigest(),
                covered_source_sha256=hashlib.sha256(covered.getvalue()).hexdigest(),
                inputs=sorted(inputs, key=lambda row: row['path']))
(root / 'package-inputs.json').write_text(json.dumps(manifest, indent=2) + '\n')
