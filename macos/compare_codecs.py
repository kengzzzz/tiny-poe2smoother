#!/usr/bin/env python3
"""Build helpers are separate; compare ARM64 and x86_64 read-only on saved GGPK."""
import argparse
from pathlib import Path
import platform
import subprocess
from verify_ooz import records

def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--game-dir",type=Path,default=Path.home()/"Library/Application Support/Path of Exile 2")
    ap.add_argument("--all-bundles",action="store_true",help="decode all chunks in each selected sample bundle")
    args=ap.parse_args()
    path=args.game_dir/"Content.ggpk"
    before=path.stat()
    with path.open("rb") as f:
        version,entries=records(f)
    print(f"GGPK v{version}",flush=True)
    for i,(name,start,length) in enumerate(entries):
        command_args=[str(path),str(start),str(length),"0" if i==0 or args.all_bundles else "24"]
        a=subprocess.check_output(["build/macos-smoke/verify-arm64",*command_args],text=True).strip()
        b=subprocess.check_output(["/usr/bin/arch","-x86_64","build/macos-smoke/verify-x86_64",*command_args],text=True).strip()
        if a != b:
            raise RuntimeError(f"{name}: ARM64 {a}; x86_64 {b}")
        print(name,a,"MATCH",flush=True)
    after=path.stat()
    if (before.st_size,before.st_mtime_ns)!=(after.st_size,after.st_mtime_ns):
        raise RuntimeError("archive changed during comparison")
    print("PASS: cross-architecture digests match; archive unchanged.",flush=True)
if __name__=="__main__":
    main()
