#!/usr/bin/env python3
"""Read-only macOS codec smoke test. No game files are written."""
import argparse
import ctypes
import hashlib
import os
from pathlib import Path
import platform
import random
import struct

CHUNK = 0x40000

def exact(f, offset, size):
    if size < 0 or offset < 0 or size > 512 * 1024 * 1024:
        raise ValueError("invalid read size or offset")
    f.seek(offset)
    data = f.read(size)
    if len(data) != size:
        raise ValueError(f"short read at {offset}")
    return data

def records(f):
    size, tag, version = struct.unpack("<I4sI", exact(f, 0, 12))
    if tag != b"GGPK" or size < 20 or (size-12) % 8:
        raise ValueError("unsupported GGPK header")
    unit = 2 if version in (2, 3) else 4
    encoding = "utf-16-le" if unit == 2 else "utf-32-le"
    def record(offset):
        size, tag = struct.unpack("<I4s", exact(f, offset, 8))
        if tag in (b"FILE", b"PDIR"):
            fixed = 44 if tag == b"FILE" else 48
            n = struct.unpack("<I", exact(f, offset+8,4))[0]
            if not (1 <= n <= 4096 and size >= fixed+n*unit):
                raise ValueError("bad GGPK name")
            name = exact(f,offset+fixed,n*unit).decode(encoding).rstrip("\0")
            return tag, name, offset+fixed+n*unit, offset+size
        return tag, "", offset+8, offset+size
    def children(offset):
        tag, _, start, end = record(offset)
        if tag != b"PDIR":
            return []
        count = struct.unpack("<I", exact(f,offset+12,4))[0]
        if count*12 > end-start:
            raise ValueError("bad GGPK directory")
        return [o for _,o in struct.iter_unpack("<IQ",exact(f,start,count*12))]
    roots = [o for (o,) in struct.iter_unpack("<Q", exact(f,12,size-12))]
    root = next(o for o in roots if record(o)[0] == b"PDIR")
    bundles = next(o for o in children(root) if record(o)[1].lower()=="bundles2")
    offsets = children(bundles)
    index = next(o for o in offsets if record(o)[1].lower()=="_.index.bin")
    candidates = [index]
    # Deterministic limited sample, including nested bundle folders on current GGPK layouts.
    folders = [o for o in offsets if record(o)[0] == b"PDIR"]
    if folders:
        for folder in folders[:3]:
            offsets.extend(children(folder))
    for o in offsets:
        tag, name, start, end = record(o)
        if o != index and tag == b"FILE" and name.lower().endswith(".bundle.bin") and 4096 <= end-start <= 32*1024*1024:
            candidates.append(o)
            if len(candidates) >= 7:
                break
    return version, [(record(o)[1],record(o)[2],record(o)[3]-record(o)[2]) for o in candidates]

def load_codec(path):
    lib = ctypes.CDLL(str(path.resolve()))
    lib.Ooz_Decompress.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_size_t]
    lib.Ooz_Decompress.restype = ctypes.c_int
    lib.Ooz_GetCompressedBufferSizeNeeded.argtypes = [ctypes.c_int]
    lib.Ooz_GetCompressedBufferSizeNeeded.restype = ctypes.c_int
    lib.Ooz_CompressBlock.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_int,
                                     ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
    lib.Ooz_CompressBlock.restype = ctypes.c_int
    return lib

def decode(lib, data, size):
    src = ctypes.create_string_buffer(data, len(data)+64)
    dst = ctypes.create_string_buffer(size+64)
    n = lib.Ooz_Decompress(src,len(data),dst,size)
    if n != size:
        raise RuntimeError(f"decode returned {n}, expected {size}")
    return dst.raw[:size]

def encode(lib, data):
    src=ctypes.create_string_buffer(data)
    cap=lib.Ooz_GetCompressedBufferSizeNeeded(len(data))
    if cap <= 0:
        raise RuntimeError("bad compression capacity")
    dst=ctypes.create_string_buffer(cap)
    n=lib.Ooz_CompressBlock(9,src,dst,len(data),1,None,None,None)
    if not 0<n<=cap:
        raise RuntimeError(f"compression returned {n}")
    return dst.raw[:n]

def decode_bundle(lib, f, start, length, limit):
    head=exact(f,start,60)
    _, _, head_size, _codec, _, output_len, _, chunks, chunk_size = struct.unpack_from("<IIIIIQQII",head)
    if not (0 < chunk_size <= 16*1024*1024 and chunks == (output_len+chunk_size-1)//chunk_size
            and 60+4*chunks <= 12+head_size <= length):
        raise ValueError("bad bundle header")
    sizes=[n for (n,) in struct.iter_unpack("<I", exact(f,start+60,4*chunks))]
    if sum(sizes) > length-12-head_size:
        raise ValueError("bad compressed sizes")
    digest=hashlib.sha256()
    offset=start+12+head_size
    count=min(chunks,limit) if limit else chunks
    for i,n in enumerate(sizes[:count]):
        block=exact(f,offset,n)
        decoded=decode(lib,block,min(chunk_size,output_len-i*chunk_size))
        digest.update(decoded)
        offset+=n
    return count,chunks,digest.hexdigest()

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--library", type=Path)
    ap.add_argument("--game-dir",type=Path)
    ap.add_argument("--all-index",action="store_true")
    args=ap.parse_args()
    cpu=platform.machine()
    lib=load_codec(args.library or Path("build/macos-smoke")/f"libooz-{cpu}.dylib")
    rng=random.Random(922)
    samples=[b"hello world\n"*22000,bytes(rng.getrandbits(8) for _ in range(CHUNK)),
             bytes((i//17)%256 for i in range(CHUNK)),b"A"*17]
    for i,data in enumerate(samples):
        packed=encode(lib,data)
        assert decode(lib,packed,len(data)) == data, f"roundtrip {i}"
        print(f"roundtrip {i}: {len(data)} -> {len(packed)} bytes OK",flush=True)
    if args.game_dir:
        archive=args.game_dir/"Content.ggpk"
        before=archive.stat()
        # Open the live GGPK read-only, and read only small index/bundle ranges.
        with archive.open("rb") as f:
            version, entries=records(f)
            print(f"GGPK version {version}; {len(entries)} candidate bundles",flush=True)
            for i,(name,start,length) in enumerate(entries):
                count,chunks,digest=decode_bundle(lib,f,start,length,0 if i==0 and args.all_index else 24)
                print(f"{name}: {count}/{chunks} chunks SHA256={digest}",flush=True)
        after=archive.stat()
        if (before.st_size,before.st_mtime_ns)!=(after.st_size,after.st_mtime_ns):
            raise RuntimeError("game file changed externally during test; results invalid")
        print("Archive size and modification time unchanged",flush=True)
    print("PASS",flush=True)

if __name__=="__main__":
    main()
