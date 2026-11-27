#!/usr/bin/env python3
"""ELF to UF2 for the RP2350 (Pico 2), standard library only.

Usage: python3 tools/elf2uf2.py <firmware.elf> [out.uf2] [--no-abs-block]

- Takes every PT_LOAD segment with file bytes and a physical address in flash
  (0x10000000 .. 0x11000000), splits it into 256-byte pages aligned on 256.
- Family id 0xE48BFF59 (RP2350, ARM Secure), flag 0x2000 (family id present).
- RP2350-E10 workaround (same as picotool >= 2.0 for flash images): a first block with the
  ABSOLUTE family (0xE48BFF57), num_blocks 2, target 0x10FFFF00 (end of the 16 MB flash
  window), payload 0xEF, flags 0x2000 | 0x8000 (extension present) and the extension word
  UF2_EXTENSION_RP2_IGNORE_BLOCK (0x9957E304) right after the 256 payload bytes, so a fixed
  boot ROM ignores it and an A2 boot ROM handles the real image correctly.
  `--no-abs-block` leaves it out.
- Prints the loadable size per segment and the total flash bytes.
"""
import struct
import sys

UF2_MAGIC_START0 = 0x0A324655
UF2_MAGIC_START1 = 0x9E5D5157
UF2_MAGIC_END = 0x0AB16F30
FLAG_FAMILY_ID = 0x00002000
FLAG_EXTENSION = 0x00008000
RP2350_ARM_S = 0xE48BFF59
ABSOLUTE = 0xE48BFF57
RP2_IGNORE_BLOCK = 0x9957E304
ABS_BLOCK_LOC = 0x10FFFF00
PAGE = 256
FLASH_LO, FLASH_HI = 0x10000000, 0x11000000


def load_segments(path):
    data = open(path, "rb").read()
    if data[:4] != b"\x7fELF" or data[4] != 1 or data[5] != 1:
        sys.exit("not a 32-bit little-endian ELF")
    (e_phoff,) = struct.unpack_from("<I", data, 28)
    e_phentsize, e_phnum = struct.unpack_from("<HH", data, 42)
    segs = []
    for i in range(e_phnum):
        p_type, p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, _f, _a = struct.unpack_from(
            "<8I", data, e_phoff + i * e_phentsize
        )
        if p_type != 1 or p_filesz == 0:
            continue
        if not (FLASH_LO <= p_paddr < FLASH_HI):
            sys.exit(f"segment at 0x{p_paddr:08x} is outside flash")
        segs.append((p_paddr, data[p_offset : p_offset + p_filesz]))
    return segs


def block(target, payload, block_no, num_blocks, family, flags, ext=None):
    data = bytearray(476)
    data[: len(payload)] = payload
    if ext is not None:
        struct.pack_into("<I", data, PAGE, ext)
    head = struct.pack(
        "<8I", UF2_MAGIC_START0, UF2_MAGIC_START1, flags, target, PAGE, block_no, num_blocks, family
    )
    return head + bytes(data) + struct.pack("<I", UF2_MAGIC_END)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    abs_block = "--no-abs-block" not in sys.argv
    if not args:
        sys.exit(__doc__)
    elf = args[0]
    out = args[1] if len(args) > 1 else elf + ".uf2"
    pages = {}
    total = 0
    for addr, blob in load_segments(elf):
        print(f"segment 0x{addr:08x} {len(blob)} bytes")
        total += len(blob)
        for i, b in enumerate(blob):
            a = addr + i
            page = pages.setdefault(a & ~(PAGE - 1), bytearray(PAGE))
            page[a & (PAGE - 1)] = b
    addrs = sorted(pages)
    blocks = []
    if abs_block:
        blocks.append(
            block(ABS_BLOCK_LOC, b"\xef" * PAGE, 0, 2, ABSOLUTE, FLAG_FAMILY_ID | FLAG_EXTENSION, RP2_IGNORE_BLOCK)
        )
    for n, a in enumerate(addrs):
        blocks.append(block(a, bytes(pages[a]), n, len(addrs), RP2350_ARM_S, FLAG_FAMILY_ID))
    with open(out, "wb") as f:
        for b in blocks:
            assert len(b) == 512
            f.write(b)
    print(f"flash bytes {total}, {len(addrs)} pages, {len(blocks)} UF2 blocks, wrote {out}")


if __name__ == "__main__":
    main()
