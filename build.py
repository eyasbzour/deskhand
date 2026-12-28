"""Builds deskhand.exe from src/ and puts it into bin/, where .mcp.json starts it.

python build.py            needs the ziglang package and Rust: rustup-init.exe -y --profile minimal --no-modify-path
                           --default-host x86_64-pc-windows-gnu (about 1 GB, afterwards: rustup self uninstall)
python build.py clippy     check only, with the same settings
"""
import os
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
CARGO = pathlib.Path.home() / ".cargo"
BUILD = CARGO / "target" / "deskhand"  # some hundred MB, so not inside the plugin

BUILD.mkdir(parents=True, exist_ok=True)
# Rust makes import libraries with dlltool. The one it brings needs an assembler, the one in Zig does not. GNU ld, the
# usual linker here, leaves holes in the import table with those libraries and the program crashes, so LLD links.
dlltool = BUILD / "dlltool.cmd"
dlltool.write_text(f'@"{sys.executable}" -m ziglang dlltool %*\n')
flags = [f"dlltool={dlltool}", "linker=rust-lld", "linker-flavor=ld.lld"]
env = {**os.environ, "CARGO_TARGET_DIR": str(BUILD), "PATH": f"{CARGO / 'bin'};{os.environ['PATH']}",
       # without the second part the program would contain the paths, and so the name, of whoever built it
       "CARGO_ENCODED_RUSTFLAGS": "\x1f".join([part for flag in flags for part in ("-C", flag)]
                                              + [f"--remap-path-prefix={pathlib.Path.home()}=~"])}
command = sys.argv[1:] or ["build", "--release"]
done = subprocess.run([CARGO / "bin" / "cargo.exe", *command, "--message-format", "short"], cwd=HERE, env=env)
if done.returncode or sys.argv[1:]:
    sys.exit(done.returncode)

exe = HERE / "bin" / "deskhand.exe"
exe.parent.mkdir(exist_ok=True)
for n in range(20):  # sessions that are running keep the old one open, and Windows then only lets it be renamed
    try:
        old = exe.with_suffix(f".old{n}")
        old.unlink(missing_ok=True)
        if exe.exists():
            exe.rename(old)
        break
    except PermissionError:
        continue
exe.write_bytes((BUILD / "release" / "deskhand.exe").read_bytes())
print(f"{exe} {exe.stat().st_size / 1e6:.1f} MB")
