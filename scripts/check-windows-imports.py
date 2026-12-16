#!/usr/bin/env python3
"""Verify that Windows PE executables do not depend on VC++ Redistributable DLLs.

Parses PE32 / PE32+ import directories directly using only the Python standard
library so the check works identically on Windows runners and Linux hosts.
"""

from __future__ import annotations

import argparse
import re
import struct
import sys
from pathlib import Path

FORBIDDEN_PATTERNS = (
    re.compile(r"^vcruntime\d+(_\d+)?\.dll$", re.IGNORECASE),
    re.compile(r"^msvcp\d+(_\d+)?\.dll$", re.IGNORECASE),
    re.compile(r"^concrt\d+\.dll$", re.IGNORECASE),
    re.compile(r"^vccorlib\d+\.dll$", re.IGNORECASE),
    re.compile(r"^vcomp\d+\.dll$", re.IGNORECASE),
    re.compile(r"^mfc\d+.*\.dll$", re.IGNORECASE),
)


def rva_to_offset(rva: int, sections: list[tuple[int, int, int, int]]) -> int | None:
    for virtual_addr, virtual_size, raw_ptr, raw_size in sections:
        span = max(virtual_size, raw_size)
        if virtual_addr <= rva < virtual_addr + span:
            offset = raw_ptr + (rva - virtual_addr)
            if offset < raw_ptr + raw_size:
                return offset
            return None
    return None


def read_cstr(data: bytes, offset: int) -> str:
    end = data.find(b"\x00", offset)
    if end == -1:
        raise ValueError(f"Unterminated string at file offset {offset:#x}")
    return data[offset:end].decode("ascii", errors="replace")


def parse_pe_imports(path: Path) -> list[str]:
    data = path.read_bytes()
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise ValueError(f"{path}: not a valid MZ/PE executable")

    pe_offset = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe_offset : pe_offset + 4] != b"PE\x00\x00":
        raise ValueError(f"{path}: missing PE signature")

    coff_offset = pe_offset + 4
    (
        _machine,
        num_sections,
        _timestamp,
        _sym_ptr,
        _num_syms,
        opt_hdr_size,
        _characteristics,
    ) = struct.unpack_from("<HHIIIHH", data, coff_offset)

    opt_offset = coff_offset + 20
    magic = struct.unpack_from("<H", data, opt_offset)[0]
    if magic == 0x10B:  # PE32
        data_dirs_offset = opt_offset + 96
        num_rva_offset = opt_offset + 92
    elif magic == 0x20B:  # PE32+
        data_dirs_offset = opt_offset + 112
        num_rva_offset = opt_offset + 108
    else:
        raise ValueError(f"{path}: unsupported PE optional header magic {magic:#x}")

    num_rva = struct.unpack_from("<I", data, num_rva_offset)[0]
    if num_rva < 2:
        return []

    # Data Directory entry 1 is the Import Table; entry 13 is the Delay Import Descriptor.
    import_rva, import_size = struct.unpack_from("<II", data, data_dirs_offset + 8)
    delay_rva, delay_size = (
        struct.unpack_from("<II", data, data_dirs_offset + 13 * 8)
        if num_rva > 13
        else (0, 0)
    )
    if (import_rva == 0 or import_size == 0) and (delay_rva == 0 or delay_size == 0):
        return []

    sections_offset = opt_offset + opt_hdr_size
    sections: list[tuple[int, int, int, int]] = []
    for i in range(num_sections):
        sec_off = sections_offset + i * 40
        virtual_size, virtual_addr, raw_size, raw_ptr = struct.unpack_from(
            "<IIII", data, sec_off + 8
        )
        sections.append((virtual_addr, virtual_size, raw_ptr, raw_size))

    imports: list[str] = []

    if import_rva != 0 and import_size != 0:
        table_offset = rva_to_offset(import_rva, sections)
        if table_offset is None:
            raise ValueError(f"{path}: import table RVA {import_rva:#x} is outside sections")

        entry_offset = table_offset
        while entry_offset + 20 <= len(data):
            orig_first_thunk, timestamp, forwarder_chain, name_rva, first_thunk = (
                struct.unpack_from("<IIIII", data, entry_offset)
            )
            if (
                orig_first_thunk == 0
                and timestamp == 0
                and forwarder_chain == 0
                and name_rva == 0
                and first_thunk == 0
            ):
                break
            name_offset = rva_to_offset(name_rva, sections)
            if name_offset is None:
                raise ValueError(f"{path}: import DLL name RVA {name_rva:#x} is outside sections")
            imports.append(read_cstr(data, name_offset))
            entry_offset += 20

    if delay_rva != 0 and delay_size != 0:
        delay_offset = rva_to_offset(delay_rva, sections)
        if delay_offset is None:
            raise ValueError(f"{path}: delay import table RVA {delay_rva:#x} is outside sections")

        entry_offset = delay_offset
        while entry_offset + 32 <= len(data):
            attrs, name_rva, *_rest = struct.unpack_from("<IIIIIIII", data, entry_offset)
            if attrs == 0 and name_rva == 0:
                break
            if name_rva != 0 and (attrs & 1):
                name_offset = rva_to_offset(name_rva, sections)
                if name_offset is None:
                    raise ValueError(
                        f"{path}: delay import DLL name RVA {name_rva:#x} is outside sections"
                    )
                imports.append(read_cstr(data, name_offset))
            entry_offset += 32

    return imports


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Verify Windows PE executables have no VC++ Redistributable DLL imports."
    )
    parser.add_argument("binaries", nargs="+", type=Path, help="PE executable paths to inspect")
    args = parser.parse_args()

    failed = False
    for binary in args.binaries:
        imports = parse_pe_imports(binary)
        print(f"{binary}: {', '.join(imports) if imports else '(no DLL imports)'}")
        forbidden = [
            dll
            for dll in imports
            if any(pattern.match(dll) for pattern in FORBIDDEN_PATTERNS)
        ]
        if forbidden:
            print(
                f"ERROR: {binary} dynamically imports VC++ Redistributable DLL(s): "
                f"{', '.join(forbidden)}",
                file=sys.stderr,
            )
            failed = True

    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
