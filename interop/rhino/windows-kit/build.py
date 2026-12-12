"""Create a byte-reproducible Windows kit for the existing public Rhino beta."""

import hashlib
from pathlib import Path
import sys
from zipfile import ZipFile, ZipInfo

HERE = Path(__file__).resolve().parent
VERSION = '0.1.0-beta.1'
BASE = 'MantisCAD-Review-' + VERSION
YAK = BASE + '-rh8_21-win.yak'
EXPECTED = 'be40295a2485c026026a9267ca71ac3770334521c5f1277ca61f4bef273c2891'


def build(folder):
    package = (folder / YAK).read_bytes()
    if hashlib.sha256(package).hexdigest() != EXPECTED:
        raise ValueError('Expected the published Rhino beta package')
    files = {YAK: package}
    for name in ('Install.cmd', 'README.txt'):
        text = (HERE / name).read_text(encoding='utf-8')
        if VERSION not in text:
            raise ValueError(f'Wrong version in {name}')
        files[name] = text.replace('\n', '\r\n').encode('utf-8')
    if EXPECTED.encode() not in files['Install.cmd'] or YAK.encode() not in files['Install.cmd']:
        raise ValueError('Installer does not reference the pinned release')
    path = folder / (BASE + '-windows.zip')
    with ZipFile(path, 'w') as archive:
        for name, data in files.items():
            entry = ZipInfo(name)
            entry.create_system = 0
            entry.external_attr = 0x20
            archive.writestr(entry, data)
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    path.with_suffix('.zip.sha256').write_bytes(f'{digest}  {path.name}\n'.encode('ascii'))
    print(digest, path)


if __name__ == '__main__':
    build(Path(sys.argv[1]))
