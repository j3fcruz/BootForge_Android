#!/usr/bin/env python3
"""Regenerates the test ISOs in this directory with pycdlib (an independent
ISO9660/Joliet/UDF writer), so the Rust parsers are checked against images they
did not produce.  `pip install pycdlib` then run this script.  Content is
deterministic; expected contents are described in tests/fs_fixtures.rs.
"""
import io, os, pycdlib

HERE = os.path.dirname(os.path.abspath(__file__))

def payload(n, seed):
    return bytes(((i * 31 + seed) % 251) for i in range(n))

def build(name, udf, joliet):
    iso = pycdlib.PyCdlib()
    kw = dict(interchange_level=3, vol_ident='BFTEST')
    if joliet: kw['joliet'] = 3
    if udf: kw['udf'] = '2.60'
    iso.new(**kw)
    def d(p, jp):
        iso.add_directory(p, joliet_path=jp if joliet else None, udf_path=jp if udf else None)
    def f(p, jp, data):
        iso.add_fp(io.BytesIO(data), len(data), p,
                   joliet_path=jp if joliet else None, udf_path=jp if udf else None)
    d('/SOURCES', '/sources'); d('/EFI', '/efi'); d('/EFI/BOOT', '/efi/boot'); d('/MANY', '/many')
    f('/BOOTMGR.;1', '/bootmgr', b'BM' * 100)
    f('/SOURCES/INSTALL.WIM;1', '/sources/install.wim', payload(300 * 1024 + 123, 7))
    f('/SOURCES/BOOT.WIM;1', '/sources/boot.wim', payload(40000, 3))
    f('/EFI/BOOT/BOOTX64.EFI;1', '/efi/boot/bootx64.efi', b'MZ' + b'\x90' * 3000)
    f('/SOURCES/LONGNAME.TXT;1', '/sources/A Long Name with Spaces and ünïcode.txt', b'hello')
    f('/EMPTY.TXT;1', '/empty.txt', b'')
    for i in range(300):  # forces multi-block directories
        f('/MANY/F%04d.DAT;1' % i, '/many/file_%04d_with_a_longer_name.dat' % i, payload(100 + i, i))
    iso.write(os.path.join(HERE, name)); iso.close()

build('udf_joliet.iso', udf=True, joliet=True)   # Windows-style bridge image
build('joliet_only.iso', udf=False, joliet=True)
build('plain.iso', udf=False, joliet=False)
