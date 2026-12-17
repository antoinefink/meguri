#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Offline evidence collector. Only dependency-notices.txt and licenses/ ship.

No fallback license guesses: cargo-about supplies SPDX analysis, actual package
files supply attribution, and missing evidence is a blocking report entry.
"""
import hashlib
from contextlib import contextmanager
from html.parser import HTMLParser
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys
import tarfile
import tomllib

OUT = Path('/out')
INTERNAL = OUT / 'internal'
LICENSES = OUT / 'licenses'
WORK = Path('/work/server/cloudflare')
TARGET = 'wasm32-unknown-unknown'
report = {'schema_version': 1, 'complete': False, 'missing_obligations': [],
          'packages': [], 'evidence': [], 'image': os.environ.get('MG_NOTICES_IMAGE')}
notices = ['Meguri Sync Cloudflare — Rust WASM software notices',
           'Conservative locked target graph, including build/dev dependencies.',
           'License choices and actual upstream attributions are included below.',
           'Build tools and JavaScript Worker assets require separate inventories.']


def missing(subject, obligation):
    report['missing_obligations'].append({'subject': subject, 'obligation': obligation})


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(name, args, cwd=WORK):
    result = subprocess.run(args, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    (INTERNAL / (name + '.stderr.txt')).write_bytes(result.stderr)
    (INTERNAL / (name + '.stdout.txt')).write_bytes(result.stdout)
    if result.returncode:
        raise ValueError(f'{name} failed (exit {result.returncode}); see internal diagnostics')
    return result.stdout


def emit(label, text):
    if not text.strip():
        raise ValueError('Empty license evidence: ' + label)
    if any(prefix in text for prefix in ('/work/', '/cargo-home/', '/cargo-target/', '/tmp/',
                                         '/usr/local/rustup/', '/home/', '/Users/', '/root/')):
        raise ValueError('Local path in distribution text: ' + label)
    # Labels and file names are logical identities, never local filesystem paths.
    name = re.sub(r'[^A-Za-z0-9_.-]', '-', label)[:100] + '-' + sha(text.encode())[:16] + '.txt'
    (LICENSES / name).write_bytes(text.encode('utf-8'))
    return 'licenses/' + name


def text_file(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError('Missing regular evidence file: ' + path.name)
    # Preserve exact bytes (including CRLF) for source and provenance digests.
    return path.read_bytes().decode('utf-8')


def identity(p):
    return p['name'] + ' ' + p['version']


def spdx_text(license_id, text):
    # cargo-about uses its local SPDX corpus. A license ID or a shortened
    # header is insufficient evidence of the full selected terms.
    required = {
        'MIT': ['Permission is hereby granted', 'THE SOFTWARE IS PROVIDED', 'OTHER DEALINGS IN THE SOFTWARE'],
        'Apache-2.0': ['Apache License', 'Version 2.0', 'END OF TERMS AND CONDITIONS'],
        'BSD-2-Clause': ['Redistribution and use', 'THIS SOFTWARE IS PROVIDED', 'POSSIBILITY OF SUCH DAMAGE'],
        'BSD-3-Clause': ['Redistribution and use', 'Neither the name', 'POSSIBILITY OF SUCH DAMAGE'],
        'ISC': ['Permission to use, copy, modify', 'THE SOFTWARE IS PROVIDED', 'USE OR PERFORMANCE'],
        'Unicode-3.0': ['UNICODE LICENSE V3', 'Permission is hereby granted',
                        'THE DATA FILES AND SOFTWARE ARE PROVIDED'],
        'Unlicense': ['free and unencumbered software', 'THE SOFTWARE IS PROVIDED', 'unlicense.org'],
        'Zlib': ['provided', 'as-is', 'altered', 'notice may not be removed'],
    }
    markers = required.get(license_id)
    checked_text = ' '.join(text.split()).casefold()
    if not markers or not all(marker.casefold() in checked_text for marker in markers):
        raise ValueError('Missing or unreviewed full SPDX terms: ' + license_id)
    return emit('spdx-' + license_id, text)


@contextmanager
def authenticated_archive(p, lock):
    label = identity(p)
    # Metadata locates the cache namespace only. Never read unpacked registry
    # files: Cargo installations need not include .cargo-checksum.json.
    root = PurePosixPath(p['manifest_path']).parent
    relative_root = root.relative_to('/cargo-home/registry/src')
    stem = p['name'] + '-' + p['version']
    if len(relative_root.parts) != 2 or relative_root.name != stem or '..' in relative_root.parts:
        raise ValueError('Unexpected registry layout: ' + label)
    archive = Path('/cargo-home/registry/cache') / relative_root.parts[0] / (stem + '.crate')
    if archive.is_symlink() or not archive.is_file():
        raise ValueError('Missing regular cached crate archive: ' + label)
    archive_bytes = archive.read_bytes()
    if not re.fullmatch(r'[0-9a-f]{64}', lock.get('checksum', '')) or sha(archive_bytes) != lock['checksum']:
        raise ValueError('Cached crate archive does not match Cargo.lock: ' + label)
    evidence = [{'file': stem + '.crate', 'sha256': lock['checksum'], 'kind': 'locked archive'}]
    # Hash first, then parse the SAME bytes. extractfile is used only for regular
    # members; nothing is extracted, linked, executed or read from the src tree.
    with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode='r:gz') as tar:
        members = {}
        for member in tar:
            path = PurePosixPath(member.name)
            if (path.is_absolute() or '..' in path.parts or not path.parts
                    or path.parts[0] != stem or member.name != path.as_posix()):
                raise ValueError('Invalid crate archive member: ' + label)
            relative = path.relative_to(stem).as_posix()
            if relative in members:
                raise ValueError('Duplicate crate archive member: ' + label)
            members[relative] = member
        read = {}

        def verified(relative):
            if relative not in read:
                member = members.get(relative)
                if member is None or not member.isfile():
                    raise ValueError('Missing regular archive evidence: ' + label + '/' + relative)
                with tar.extractfile(member) as stream:
                    data = stream.read()
                read[relative] = data.decode('utf-8')
                evidence.append({'file': relative, 'sha256': sha(data),
                                 'archive_sha256': lock['checksum']})
            return read[relative]

        manifest = tomllib.loads(verified('Cargo.toml'))['package']
        if (manifest['name'], manifest['version']) != (p['name'], p['version']):
            raise ValueError('Archived package identity mismatch: ' + label)
        if manifest.get('license') != p.get('license'):
            raise ValueError('Archived license declaration differs from metadata: ' + label)
        yield manifest, members, verified, evidence


def shared_rsqlite_license(p, lock, manifest, packages, locked):
    # Independently reviewed: both exact crates share this repository's MIT
    # LICENSE, although rsqlite-vfs packages neither a LICENSE nor authors.
    repository = 'https://github.com/Spxg/sqlite-wasm-rs'
    if (lock['checksum'] != '353b74f9810d5b085b6c42c9d86a5f0fdb795553235cdd48753b32e3809d18a7'
            or manifest.get('license') != 'MIT'
            or manifest.get('repository') != repository or p.get('repository') != repository):
        raise ValueError('Unreviewed rsqlite-vfs shared-license identity')
    siblings = [s for s in packages.values()
                if (s['name'], s['version'], s.get('source'))
                == ('sqlite-wasm-rs', '0.6.3', p['source'])]
    if len(siblings) != 1:
        raise ValueError('Missing exact sqlite-wasm-rs 0.6.3 shared-license sibling')
    sibling = siblings[0]
    sibling_lock = locked.get((sibling['name'], sibling['version'], sibling['source']))
    if (sibling_lock is None or sibling_lock.get('checksum')
            != 'a6cd504cecbfe7eef649988840f9a6cb768d11085efec138f8e99f160632d867'):
        raise ValueError('Unreviewed sqlite-wasm-rs shared-license archive')
    with authenticated_archive(sibling, sibling_lock) as (source, _, verified, evidence):
        if (source.get('license') != 'MIT' or source.get('repository') != repository
                or sibling.get('repository') != repository):
            raise ValueError('Shared-license sibling repository or license mismatch')
        text = verified('LICENSE')
        digest = sha(text.encode('utf-8'))
        if (digest != 'e1c1975c3474cce31722836f101a40ffaf1cc784e4d2f38ce3e77b9712934e78'
                or 'Copyright (c) 2024 Spxg' not in text):
            raise ValueError('Unreviewed sqlite-wasm-rs shared MIT LICENSE')
        license_file = spdx_text('MIT', text)
        return license_file, {
            'kind': 'independently reviewed shared repository MIT license supplement',
            'applies_to': identity(p), 'repository': repository,
            'source_package': identity(sibling), 'file': 'LICENSE', 'sha256': digest,
            'archive_sha256': sibling_lock['checksum'], 'source_evidence': evidence,
        }


def package_notices(p, lock, choices, packages, locked):
    label = identity(p)
    chunks = {}
    supplements = []
    with authenticated_archive(p, lock) as (manifest, members, verified, evidence):
        # Include nested bundled-library terms, once per member. The explicit
        # license-file field may identify a file with an unconventional name.
        selected = set()
        for relative, member in members.items():
            path = PurePosixPath(relative)
            if not member.isdir() and re.match(
                    r'(?i)^(licen[cs]e|copying|notice|copyright|authors|unlicense)([._-]|$)', path.name):
                if path.suffix.lower() not in {'.rs', '.c', '.h', '.py', '.json'}:
                    selected.add(relative)
        declared = manifest.get('license-file')
        if declared:
            path = PurePosixPath(declared)
            if path.is_absolute() or '..' in path.parts:
                raise ValueError('License file outside authenticated archive: ' + label)
            if path.suffix.lower() in {'.rs', '.c', '.h', '.py', '.json'}:
                raise ValueError('Declared license file needs scoped notice extraction: ' + label)
            selected.add(path.as_posix())
        for relative in sorted(selected):
            data = verified(relative)
            if data.strip():
                chunks[relative] = data

        # cargo-about's target filtering omits these native-only packages from
        # the conservative metadata inventory. Only these reviewed archives and
        # complete, byte-identical MIT texts may supply the missing choice.
        reviewed_mit = {
            ('libsqlite3-sys', '0.39.1'): (
                '14a5f01b87b92705d07b433c06f96cbc764637d81a0bffb5734ce17cf0f9a2b3',
                'LICENSE', 'c10c1f27337546471e5f7e4e97fdd398b35b9d4e126115dcd22de8d8e65abf6f'),
            ('time-macros', '0.2.32'): (
                '7e689342a48d2ea927c87ea50cabf8594854bf940e9310208848d680d668ed85',
                'LICENSE-MIT', '2537228d9a1b44a5dc595241349cae7090b326c8de165aaf89bfddef4a00d0fc'),
            ('vcpkg', '0.2.15'): (
                'accd4ea62f7bb7a82fe23066fb0957d48ef677f6eeb8215f372f52e48bb32426',
                'LICENSE-MIT', '016d20f335060a70e79d9fcf8dfaa6201114d65d592211f4bdfb8ae9ca2bc1dc'),
        }
        fallback = reviewed_mit.get((p['name'], p['version']))
        if not choices and fallback:
            archive_digest, relative, digest = fallback
            text = verified(relative)
            if lock['checksum'] != archive_digest or sha(text.encode('utf-8')) != digest:
                raise ValueError('Unreviewed native-only MIT license fallback: ' + label)
            choices.append(('MIT', spdx_text('MIT', text)))
            evidence.append({'kind': 'independently reviewed native-only MIT fallback',
                             'file': relative, 'sha256': digest, 'archive_sha256': archive_digest})

        if (p['name'], p['version']) == ('rsqlite-vfs', '0.2.0'):
            license_file, supplement = shared_rsqlite_license(p, lock, manifest, packages, locked)
            supplements.append(license_file)
            evidence.append(supplement)

        # Only the license comments are published, never implementation code.
        special = {'libsqlite3-sys': ['sqlite3/sqlite3.h'],
                   'zstd-sys': ['zstd/lib/common/xxhash.h']}
        for relative in special.get(p['name'], []):
            data = verified(relative)
            comment = re.match(r'\s*/\*(.*?)\*/', data, re.S)
            if not comment or not re.search(r'(?i)public.domain|copyright|redistribution', comment[1]):
                raise ValueError('Missing bundled license comment: ' + label + '/' + relative)
            chunks[relative + ' (license comment only)'] = comment[1].strip()
        # Some archives omit full terms. Keep their authenticated declaration
        # and authors alongside cargo-about's complete, locally supplied SPDX
        # text, without inventing a copyright holder or accepting a mere ID.
        authors = manifest.get('authors', [])
        if not chunks and not supplements:
            if not choices:
                missing(label, 'No packaged notices or verified cargo-about full license text')
            if any(c[0] in {'MIT', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC'} for c in choices) and not authors:
                missing(label, 'Archive omits notices and author attribution; independently reviewed supplement required')
        chunks['Cargo.toml (authenticated licensing metadata; full selected terms referenced separately)'] = json.dumps(
            {'name': manifest['name'], 'version': manifest['version'],
             'license': manifest.get('license'), 'authors': authors}, ensure_ascii=False, indent=2)
    joined = '\n\n'.join(name + '\n\n' + data for name, data in chunks.items())
    if p['name'] == 'libsqlite3-sys' and not any(
            term in joined.lower() for term in ('public domain', 'author disclaims copyright')):
        missing(label, 'Bundled SQLite public-domain dedication')
    if p['name'] == 'zstd-sys':
        if not any(e['file'] == 'zstd/LICENSE' for e in evidence):
            missing(label, 'Bundled zstd upstream LICENSE')
        if not any(e['file'] == 'zstd/lib/common/xxhash.h' for e in evidence):
            missing(label, 'Bundled xxHash attribution')
    return [emit(p['name'] + '-' + p['version'] + '-upstream', label + '\n\n' + joined),
            *supplements], evidence


class PlainHTML(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.parts = []
        self.hidden = 0

    def handle_starttag(self, tag, attrs):
        if tag in {'script', 'style'}:
            self.hidden += 1
        if tag in {'p', 'div', 'br', 'li', 'pre', 'h1', 'h2', 'h3', 'tr'}:
            self.parts.append('\n')

    def handle_endtag(self, tag):
        if tag in {'script', 'style'}:
            self.hidden -= 1
        self.parts.append('\n' if tag in {'p', 'div', 'li', 'pre', 'tr'} else '')

    def handle_data(self, data):
        if not self.hidden:
            self.parts.append(data)


def rust_notices():
    report['rustup_toolchain'] = run('rustup-toolchain', ['rustup', 'show', 'active-toolchain']).decode().strip()
    installed = run('rustup-targets', ['rustup', 'target', 'list', '--installed']).decode().splitlines()
    if TARGET not in installed:
        raise ValueError('rustup does not list the WASM standard-library component as installed')
    sysroot = Path(run('sysroot', ['rustc', '--print', 'sysroot']).decode().strip())
    version = run('rustc', ['rustc', '-vV']).decode()
    report['rustc'] = version
    docs = sysroot / 'share/doc/rust'
    manifest = sysroot / ('lib/rustlib/manifest-rust-std-' + TARGET)
    report['rust_std_manifest_sha256'] = sha(manifest.read_bytes())
    libdir = sysroot / 'lib/rustlib' / TARGET / 'lib'
    libraries = sorted(libdir.glob('*.rlib'))
    if not libraries:
        raise ValueError('Installed rustup target standard libraries are missing')
    report['rust_std_libraries'] = [{'file': p.name, 'sha256': sha(p.read_bytes())} for p in libraries]
    manifest_text = text_file(manifest)
    if not all(p.name in manifest_text for p in libraries):
        missing('Rust std', 'rustup component manifest must identify the installed target libraries')
    files = set()
    if docs.is_dir():
        candidates = list(docs.iterdir())
        if (docs / 'licenses').is_dir():
            candidates.extend((docs / 'licenses').rglob('*'))
        for path in candidates:
            if path.is_file() and (path.name.upper().startswith(('LICENSE', 'COPYRIGHT', 'NOTICE'))
                                   or 'licenses' in path.relative_to(docs).parts):
                files.add(path)
    # COPYRIGHT.html inventories the entire compiler, rustdoc and other tools.
    # Keep it as original internal evidence, not a runtime distribution input.
    # Its public release source-path literals do not establish a private build
    # path leak and are not grounds for editing any upstream license text.
    # COPYRIGHT-library.html covers std and compiler-builtins. Together with the
    # installed MIT/Apache texts it supplies the relevant runtime license inventory.
    runtime = {'COPYRIGHT-library.html', 'licenses/MIT.txt', 'licenses/Apache-2.0.txt'}
    texts = []
    retained = INTERNAL / 'rust-inputs'
    retained.mkdir()
    for path in sorted(files):
        relative = path.relative_to(docs)
        try:
            data = text_file(path)
            saved = retained / relative
            saved.parent.mkdir(parents=True, exist_ok=True)
            saved.write_bytes(data.encode('utf-8'))
            report['evidence'].append({'component': 'Rust toolchain',
                                       'file': path.relative_to(sysroot).as_posix(),
                                       'sha256': sha(data.encode('utf-8')),
                                       'runtime_notice': relative.as_posix() in runtime,
                                       'retained': saved.relative_to(OUT).as_posix()})
            if relative.as_posix() not in runtime:
                continue
            if path.suffix == '.html':
                parser = PlainHTML()
                parser.feed(data)
                data = ''.join(parser.parts)
            if data.strip():
                texts.append(data)
            notices.append('Rust runtime: ' + emit('rust-' + path.name, data))
        except Exception as error:
            missing('Rust toolchain ' + relative.as_posix(), str(error))
    checked_text = ' '.join('\n'.join(texts).split()).casefold()
    for name in sorted(runtime | {'COPYRIGHT.html'}):
        if docs / name not in files:
            missing('Rust std', 'Installed rustup ' + name + ' evidence')
    for label, marker in [('MIT', 'Permission is hereby granted'),
                          ('Apache-2.0', 'Apache License'),
                          ('Apache-2.0 complete terms', 'END OF TERMS AND CONDITIONS'),
                          ('LLVM exception', 'LLVM Exceptions to the Apache 2.0 License'),
                          ('LLVM exception terms', 'As an exception, if')]:
        if marker.casefold() not in checked_text:
            missing('Rust std/compiler-builtins', label + ' text from the installed rustup toolchain')


def gather():
    # The orchestrator mounts this exact root file read-only at runtime. It is
    # deliberately not copied into the restricted runner or the distribution.
    policy = text_file(Path('/evidence/LICENSING.md'))
    policy_statement = ("Independently authored Meguri code and documentation use the [MIT License](LICENSE), "
                        "following Antoine's 2026-11-17 decision. This replaces the earlier MPL-2.0 choice "
                        "for that first-party material.")
    if policy_statement not in policy:
        raise ValueError('Root LICENSING.md does not contain the governing MIT policy paragraph')
    report['first_party_policy'] = {'file': 'LICENSING.md', 'sha256': sha(policy.encode()),
                                    'statement': policy_statement}
    module = Path('/module.wasm').read_bytes()
    if not module.startswith(b'\x00asm\x01\x00\x00\x00'):
        raise ValueError('Input is not a version-1 WASM module')
    lock_bytes = (WORK / 'Cargo.lock').read_bytes()
    report.update(module_sha256=sha(module), lock_sha256=sha(lock_bytes), target=TARGET,
                  binding='Inventory for supplied module bytes; conservative graph, not a linker/build attestation')
    notices.extend(['Module SHA-256: ' + report['module_sha256'],
                    'Cargo.lock SHA-256: ' + report['lock_sha256']])
    metadata = json.loads(run('metadata', ['cargo', 'metadata', '--format-version', '1',
                                         '--locked', '--offline', '--filter-platform', TARGET]))
    packages = {p['id']: p for p in metadata['packages']}
    nodes = {p['id']: p for p in metadata['resolve']['nodes']}
    pending = [metadata['resolve']['root']]
    selected = set()
    while pending:
        key = pending.pop()
        if key in selected:
            continue
        selected.add(key)
        pending.extend(d['pkg'] for d in nodes[key]['deps'])
    locked = {(p['name'], p['version'], p.get('source')): p
              for p in tomllib.loads(lock_bytes.decode())['package']}
    about = {}
    try:
        # CARGO_NET_OFFLINE and Docker's network=none apply to cargo-about too.
        raw = json.loads(run('about', ['cargo', 'about', 'generate', '--locked', '--target', TARGET,
                                      '--config', '/notices/about.toml', '--format', 'json']))
        report['cargo_about_version'] = run('about-version', ['cargo', 'about', '--version']).decode().strip()
        report['evidence'].append({'component': 'cargo-about local SPDX analysis',
                                   'file': 'internal/about.stdout.txt',
                                   'sha256': sha((INTERNAL / 'about.stdout.txt').read_bytes())})
        for item in raw['licenses']:
            try:
                license_id, text = item['id'], item['text']
                license_file = spdx_text(license_id, text)
                for user in item['used_by']:
                    crate = user['crate']
                    about.setdefault((crate['name'], crate['version']), []).append((license_id, license_file))
            except Exception as error:
                missing('cargo-about', str(error))
    except Exception as error:
        missing('cargo-about', str(error))
    for key in sorted(selected, key=lambda k: identity(packages[k])):
        p = packages[key]
        row = {'name': p['name'], 'version': p['version'], 'license': p.get('license'),
               'module_sha256': report['module_sha256'], 'lock_sha256': report['lock_sha256'],
               'features': nodes[key]['features'],
               'dependencies': sorted(identity(packages[d['pkg']]) for d in nodes[key]['deps']),
               'license_files': [], 'evidence': []}
        report['packages'].append(row)
        lock = locked.get((p['name'], p['version'], p['source']))
        if lock is None:
            missing(identity(p), 'Exact package identity in Cargo.lock')
            continue
        try:
            if p['source']:
                if not p['source'].startswith('registry+'):
                    raise ValueError('Unsupported non-registry dependency; supply independently reviewed evidence')
                row['registry_checksum'] = lock['checksum']
                choices = list(about.get((p['name'], p['version']), []))
                row['license_files'], row['evidence'] = package_notices(p, lock, choices, packages, locked)
                if not choices:
                    missing(identity(p), 'cargo-about SPDX license analysis and complete license text')
                row['spdx_choices'] = [choice[0] for choice in choices]
                row['license_files'].extend(choice[1] for choice in choices)
                # Copyleft needs delivery evidence beyond an SPDX text.
                if any(c[0] not in {'MIT', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC',
                                    'Unicode-3.0', 'Unlicense', 'Zlib'} for c in choices):
                    missing(identity(p), 'Review and satisfy source/other obligations for selected license')
            elif p['name'] in {'meguri-model', 'meguri-sync-cloudflare'}:
                if p['license'] != 'MIT':
                    raise ValueError('First-party license changed; review source distribution obligations')
                row['license_files'] = [emit('meguri-MIT', text_file(Path('/evidence/server-LICENSE')))]
                if p['name'] == 'meguri-model':
                    provenance = text_file(Path('/evidence/server-NOTICE'))
                    statement = 'The independently authored meguri-model files are licensed under MIT.'
                    if statement not in provenance:
                        raise ValueError('Missing meguri-model independent authorship/license provenance')
                    row['provenance'] = {'statement': statement, 'notice_sha256': sha(provenance.encode())}
                    row['provenance']['policy_sha256'] = sha(policy.encode())
                    row['provenance']['policy_statement'] = policy_statement
                    root = Path(p['manifest_path']).parent
                    inputs = [root / 'Cargo.toml', Path('/work/core/Cargo.toml')]
                    inputs += sorted((root / 'src').rglob('*.rs'))
                    row['source_inputs'] = []
                    for f in inputs:
                        data = text_file(f).encode()
                        row['source_inputs'].append({'file': f.relative_to(Path('/work')).as_posix(),
                                                     'sha256': sha(data)})
                        if b'MPL-2.0' in data:
                            missing(identity(p), 'MPL terms in source conflict with MIT metadata; establish obligations')
            else:
                raise ValueError('Unrecognized local package; provide license and provenance evidence')
        except Exception as error:
            missing(identity(p), str(error))
        notices.extend(['', identity(p) + ' — ' + str(p.get('license')),
                        'Module SHA-256: ' + report['module_sha256'],
                        'Lock SHA-256: ' + report['lock_sha256']])
        if row.get('registry_checksum'):
            notices.append('Registry package SHA-256: ' + row['registry_checksum'])
        notices.extend(sorted(set(row['license_files'])))
    for native in ('libsqlite3-sys', 'zstd-sys', 'meguri-model'):
        if not any(p['name'] == native for p in report['packages']):
            missing(native, 'Required component absent from resolved target inventory')
    try:
        rust_notices()
    except Exception as error:
        missing('Rust std/LLVM', str(error))
    if sha((WORK / 'Cargo.lock').read_bytes()) != report['lock_sha256']:
        missing('Cargo.lock', 'Input changed during collection')
    if sha(Path('/module.wasm').read_bytes()) != report['module_sha256']:
        missing('WASM module', 'Input changed during collection')


def main():
    INTERNAL.mkdir(exist_ok=True)
    LICENSES.mkdir(exist_ok=True)
    try:
        gather()
    except Exception as error:
        missing('collector', str(error))
    report['distribution'] = [{'file': 'licenses/' + p.name, 'sha256': sha(p.read_bytes())}
                              for p in sorted(LICENSES.glob('*.txt'))]
    if not report['distribution']:
        missing('licenses', 'No nonempty license texts collected')
    report['complete'] = not report['missing_obligations']
    if not report['complete']:
        notices.insert(0, 'INCOMPLETE — DO NOT ADOPT FOR DISTRIBUTION; see internal/completeness.json')
    (OUT / 'dependency-notices.txt').write_text('\n'.join(notices) + '\n', encoding='utf-8')
    (INTERNAL / 'completeness.json').write_text(json.dumps(report, indent=2, sort_keys=True) + '\n')
    uid, gid = int(os.environ['MG_OUTPUT_UID']), int(os.environ['MG_OUTPUT_GID'])
    for path in [OUT, *OUT.rglob('*')]:
        os.chown(path, uid, gid, follow_symlinks=False)
    return 0 if report['complete'] else 1


if __name__ == '__main__':
    sys.exit(main())
