"""Build the signed update manifest from release workflow artifacts."""

import json
import sys
import tomllib
from pathlib import Path


def main():
    directory = Path(sys.argv[1])
    version = tomllib.loads(Path('Cargo.toml').read_text())['package']['version']
    platforms = {}
    for platform, extension in {
        'macos-aarch64': '.zip',
        'macos-x86_64': '.zip',
        'linux-x86_64': '',
        'windows-x86_64': '.exe',
    }.items():
        payload = directory / f'kimaier-update-{platform}{extension}'
        signature = payload.with_name(f'{payload.name}.sig').read_text().strip()
        if not payload.is_file() or not signature:
            raise ValueError(f'Missing signed payload for {platform}')
        platforms[platform] = {'signature': signature}
    manifest = {'version': version, 'platforms': platforms}
    (directory / 'latest-gpui.json').write_text(json.dumps(manifest, indent=2) + '\n')


if __name__ == '__main__':
    main()
