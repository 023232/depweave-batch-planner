"""Offline builds and bounded child processes for a private verifier workspace."""

from __future__ import annotations

import os
import re
import shutil
import signal
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Result:
    status: str
    code: int | None
    text: str

    @property
    def ok(self) -> bool:
        return self.status == "complete" and self.code == 0


def executable(name: str) -> str:
    chosen = os.environ.get(name.upper()) or name
    location = shutil.which(chosen)
    if not location:
        raise RuntimeError("missing toolchain")
    # Keep the final component intact for rustup dispatch through symlinks.
    return os.path.abspath(location)


def put_files(folder: Path, content: dict[str, bytes]) -> None:
    folder.mkdir(mode=0o755, exist_ok=True)
    folder.chmod(0o755)
    for name, raw in content.items():
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.parent.chmod(0o755)
        path.write_bytes(raw)
        path.chmod(0o644)


def _limit_child() -> None:
    # Called only on Linux after fork, never during Cargo or compiler execution.
    import resource

    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    _, hard = resource.getrlimit(resource.RLIMIT_AS)
    limit = 2 * 1024 * 1024 * 1024
    if hard != resource.RLIM_INFINITY:
        limit = min(limit, hard)
    resource.setrlimit(resource.RLIMIT_AS, (limit, limit))


class Runtime:
    def __init__(self, folder: Path, timeouts: dict):
        self.timeouts = timeouts
        self.root = folder
        self.root.chmod(0o755)
        self.project = folder / "p"
        self.control = folder / "r"
        self.check = folder / "v"
        self.out = folder / "o"
        self.out.mkdir()
        self.out.chmod(0o700)
        self.drop = sys.platform.startswith("linux") and os.geteuid() == 0
        if self.drop:
            os.chown(self.out, 65534, 65534)
        self.cargo = executable("cargo")
        self.rustc = executable("rustc")
        keep = {
            "PATH", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET",
            "SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT", "SYSTEMDRIVE", "PROGRAMFILES",
            "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER", "RUSTDOC", "LD_LIBRARY_PATH",
            "DYLD_LIBRARY_PATH", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE",
        }
        self.env = {k: v for k, v in os.environ.items() if k.upper() in keep}
        # rustup normally locates the installed toolchain through the original
        # home. Capture its default before giving the child a clean writable one.
        if not self.env.get("RUSTUP_HOME"):
            rustup = Path.home() / ".rustup"
            if rustup.is_dir():
                self.env["RUSTUP_HOME"] = str(rustup)
        self.env.update({
            "CARGO": self.cargo,
            "RUSTC": self.rustc,
            "HOME": str(self.out),
            "USERPROFILE": str(self.out),
            "TMP": str(self.out),
            "TEMP": str(self.out),
            "TMPDIR": str(self.out),
            "CARGO_HOME": str(self.out / "c"),
            "CARGO_INCREMENTAL": "0",
            "CARGO_NET_OFFLINE": "true",
            "CARGO_BUILD_JOBS": "1",
            "CARGO_TARGET_DIR": str(self.out / "t"),
            "CARGO_TERM_COLOR": "never",
            "RUST_BACKTRACE": "0",
            "LC_ALL": "C",
        })
        flags = ["-Funsafe_code", "-Dwarnings"]
        key = "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER"
        linker = self.env.pop(key, None)
        if os.name == "nt" and linker:
            version = self.run([self.rustc, "-vV"], "compile")
            if not version.ok:
                raise RuntimeError("compiler unavailable")
            if "host: x86_64-pc-windows-gnu" in version.text.splitlines():
                self.env[key] = os.path.abspath(linker)
                flags.append("-Clink-self-contained=yes")
        self.env["RUSTFLAGS"] = " ".join(flags)
        self.env["RUSTDOCFLAGS"] = " ".join(flags)
        self.direct = [self.rustc, "--edition=2021", "-O", *flags]
        if key in self.env:
            self.direct.append("-Clinker=" + self.env[key])
        self.lib = self.out / "t" / "release" / "libdepweave.rlib"

    def binary(self, name: str) -> str:
        return str(self.out / (name + (".exe" if os.name == "nt" else "")))

    def run(self, args: list[str], kind: str, variant: int = 0) -> Result:
        env = self.env.copy()
        if variant:
            env["DW_VARIANT"] = str(variant)
        options = {}
        if os.name == "posix":
            options["start_new_session"] = True
        if self.drop:
            options.update(user=65534, group=65534, extra_groups=[])
        if sys.platform.startswith("linux") and kind != "compile":
            options["preexec_fn"] = _limit_child
        # Cargo also searches the invocation directory's ancestors for config.
        # Start it at the filesystem root and name the manifest explicitly.
        cwd = self.root.anchor if args[0] == self.cargo else self.root
        with subprocess.Popen(
            args, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, **options,
        ) as process:
            try:
                output, _ = process.communicate(timeout=self.timeouts[kind])
            except subprocess.TimeoutExpired:
                if os.name == "posix":
                    try:
                        os.killpg(process.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                else:
                    process.kill()
                process.communicate()
                return Result("timeout", None, "")
            if len(output) > 131072:
                return Result("output", process.returncode, "")
            return Result("complete", process.returncode, output.decode("utf-8", "replace").replace("\r\n", "\n"))

    def _cargo_build(self, project: Path) -> Result:
        return self.run([
            self.cargo, "build", "--manifest-path", str(project / "Cargo.toml"),
            "--release", "--all-targets", "--locked", "--offline", "--jobs", "1",
        ], "compile")

    def build(self) -> Result:
        # Exercise the exact Cargo, rustc, linker and child permissions used for
        # grading. A broken toolchain must not be scored as a submission error.
        smoke = self.root / "h"
        put_files(smoke, {
            "Cargo.toml": b'[package]\nname = "dw_smoke"\nversion = "0.0.1"\nedition = "2021"\n',
            "Cargo.lock": b'version = 4\n[[package]]\nname = "dw_smoke"\nversion = "0.0.1"\n',
            "src/main.rs": b'fn main() { println!("dw-ok"); }\n',
        })
        if not self._cargo_build(smoke).ok:
            raise RuntimeError("toolchain build probe failed")
        program = Path(self.binary("dw_smoke")).name
        probe = self.run([str(self.lib.parent / program)], "discovery")
        if not probe.ok or probe.text.strip() != "dw-ok":
            raise RuntimeError("toolchain execution probe failed")
        return self._cargo_build(self.project)

    def compile_check(self) -> Result:
        return self.run([
            *self.direct, str(self.check / "check.rs"), "--extern", "depweave=" + str(self.lib),
            "-o", self.binary("check"),
        ], "compile")

    def compile_control(self) -> Result:
        return self.run([
            *self.direct, "--crate-name", "depweave", "--crate-type", "lib", str(self.control / "lib.rs"),
            "-o", str(self.out / "libcontrol.rlib"),
        ], "compile")

    def compile_suite(self, source: str, binary: str, control: bool = False) -> Result:
        library = self.out / "libcontrol.rlib" if control else self.lib
        return self.run([
            *self.direct, "--test", str(self.project / "tests" / source),
            "--extern", "depweave=" + str(library), "-o", self.binary(binary),
        ], "compile")

    def suite(self, binary: str, expected: list[str], variant: int = 0) -> tuple[str, list[str]]:
        program = self.binary(binary)
        listing = self.run([program, "--list", "--format", "terse"], "discovery", variant)
        if not listing.ok or not expected:
            return "discovery", []
        if sorted(listing.text.splitlines()) != sorted(name + ": test" for name in expected):
            return "discovery", []
        result = self.run([
            program, "--test-threads=1", "--format", "pretty", "--color", "never", "--nocapture",
        ], "suite", variant)
        return classify(result, expected)


def classify(result: Result, expected: list[str]) -> tuple[str, list[str]]:
    """Accept only complete libtest results. Compiler and process failures never count."""
    if result.status != "complete":
        return result.status, []
    if not expected or result.code not in (0, 101):
        return "incomplete", []
    lines = result.text.splitlines()
    headers = [line for line in lines if line.startswith("running ")]
    noun = "test" if len(expected) == 1 else "tests"
    if headers != [f"running {len(expected)} {noun}"]:
        return "incomplete", []
    records = []
    for line in lines:
        if line.startswith("test "):
            match = re.fullmatch(r"test ([A-Za-z_][A-Za-z_0-9]*) \.\.\. (ok|FAILED)", line)
            if match:
                records.append(match.groups())
            elif not line.startswith("test result: "):
                return "incomplete", []
    if sorted(name for name, _ in records) != sorted(expected) or len(set(expected)) != len(expected):
        return "incomplete", []
    failed = sorted(name for name, status in records if status == "FAILED")
    verdict = "FAILED" if failed else "ok"
    passed = len(expected) - len(failed)
    summaries = [line for line in lines if line.startswith("test result: ")]
    prefix = (
        f"test result: {verdict}. {passed} passed; {len(failed)} failed; "
        "0 ignored; 0 measured; 0 filtered out;"
    )
    if len(summaries) != 1 or not summaries[0].startswith(prefix):
        return "incomplete", []
    if result.code != (101 if failed else 0):
        return "incomplete", []
    return ("failed" if failed else "passed"), failed
