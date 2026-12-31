"""Submission snapshot and lexical constraints for the documented Rust subset."""

from __future__ import annotations

import os
import re
import stat
import unicodedata
from pathlib import Path


class Rejection(Exception):
    """A controlled, path-free reason suitable for the JSON report."""


FROZEN = (
    "Cargo.lock",
    "Cargo.toml",
    "instruction.md",
    "src/lib.rs",
    "src/kernel.rs",
    "examples/probe.rs",
    "tests/public.rs",
)
DIRS = {"src", "tests", "examples"}
FORBIDDEN = set("unsafe extern mod static macro_rules macro include cfg".split())
MODULES = set(
    "array borrow boxed cell cmp collections convert default fmt hash hint iter marker "
    "mem num ops option primitive rc result slice str string vec".split()
)
MACROS = set(
    "assert assert_eq assert_ne debug_assert debug_assert_eq debug_assert_ne "
    "matches vec format unreachable".split()
)
WORD = re.compile(r"[A-Za-z_][A-Za-z_0-9]*")
LIFETIME = re.compile(r"'[A-Za-z_][A-Za-z_0-9]*")


def _link(info: os.stat_result) -> bool:
    return stat.S_ISLNK(info.st_mode) or bool(
        getattr(info, "st_file_attributes", 0) & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0)
    )


def _read(path: Path, info: os.stat_result, limit: int) -> bytes:
    if _link(info) or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise Rejection("file-type")
    flags = os.O_RDONLY
    for name in ("O_BINARY", "O_NOFOLLOW", "O_NONBLOCK"):
        flags |= getattr(os, name, 0)
    fd = os.open(path, flags)
    with os.fdopen(fd, "rb") as stream:
        current = os.fstat(stream.fileno())
        if not stat.S_ISREG(current.st_mode) or current.st_nlink != 1:
            raise Rejection("file-type")
        if not os.path.samestat(info, current):
            raise Rejection("unstable-tree")
        return stream.read(limit + 1)


def snapshot(root: Path, base: Path, rubric: dict) -> dict[str, bytes]:
    expected = {name: (base / name).read_bytes() for name in FROZEN}
    allowed = set(expected).union(rubric["editable"])
    content = {}
    try:
        for part in ("", *sorted(DIRS)):
            folder = root / part
            info = folder.lstat()
            if _link(info) or not stat.S_ISDIR(info.st_mode):
                raise Rejection("directory-type")
            required = {name.split("/")[-1] for name in allowed if name.rpartition("/")[0] == part}
            if not part:
                required |= DIRS
            with os.scandir(folder) as entries:
                found = set()
                for entry in entries:
                    if entry.name not in required:
                        raise Rejection("extra-entry")
                    found.add(entry.name)
                if found != required:
                    raise Rejection("missing-entry")
            for leaf in sorted(required):
                if not part and leaf in DIRS:
                    continue
                name = f"{part}/{leaf}" if part else leaf
                path = root / name
                limit = len(expected[name]) if name in expected else rubric["source_limits"]["bytes"]
                raw = _read(path, path.lstat(), limit)
                if name in expected and raw != expected[name]:
                    raise Rejection("changed-" + name.replace("/", "-"))
                content[name] = raw
    except (OSError, ValueError) as exc:
        raise Rejection("unreadable-tree") from exc
    return content


def _tokens(source: str) -> list[str]:
    """Tokenize comments, strings and lifetimes before checking paths or attributes."""
    out = []
    i = 0
    while i < len(source):
        if source.startswith("//", i):
            i = source.index("\n", i) + 1
        elif source.startswith("/*", i):
            depth = 1
            i += 2
            while depth and i < len(source):
                if source.startswith("/*", i):
                    depth += 1
                    i += 2
                elif source.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
            if depth:
                raise Rejection("comment")
        elif source[i] == '"':
            first = i
            i += 1
            while i < len(source) and source[i] != '"':
                i += 2 if source[i] == "\\" else 1
            if i >= len(source):
                raise Rejection("string")
            i += 1
            out.append(source[first:i])
        elif source[i] == "'":
            life = LIFETIME.match(source, i)
            if life is None:
                raise Rejection("literal")
            out.append(life.group())
            i = life.end()
        elif (word := WORD.match(source, i)) is not None:
            i = word.end()
            if source[i:i + 1] in {'"', "#", "'"}:
                raise Rejection("prefix")
            out.append(word.group())
        elif source[i] in " \n":
            i += 1
        elif not source[i].isascii():
            raise Rejection("identifier")
        elif source.startswith("::", i):
            out.append("::")
            i += 2
        else:
            out.append(source[i])
            i += 1
    return out


def _attribute(tokens: list[str], index: int, regression: bool) -> None:
    rest = tokens[index:index + 7]
    if regression and rest[:4] == ["#", "[", "test", "]"]:
        return
    if rest[:4] in (["#", "[", "inline", "]"], ["#", "[", "must_use", "]"]):
        return
    if rest == ["#", "[", "inline", "(", "always", ")", "]"]:
        return
    if rest[:4] == ["#", "[", "derive", "("]:
        cursor = index + 4
        while cursor < len(tokens) and (WORD.fullmatch(tokens[cursor]) or tokens[cursor] == ","):
            cursor += 1
        if tokens[cursor:cursor + 2] == [")", "]"]:
            return
    raise Rejection("attribute")


def validate(raw: bytes, limits: dict, regression: bool) -> list[str]:
    if len(raw) > limits["bytes"]:
        raise Rejection("size")
    try:
        source = raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise Rejection("encoding") from exc
    if not source.endswith("\n") or source.startswith("\ufeff"):
        raise Rejection("file-format")
    lines = source[:-1].split("\n")
    if len(lines) > limits["lines"]:
        raise Rejection("lines")
    for line in lines:
        if len(line) > limits["columns"] or line.rstrip() != line:
            raise Rejection("line-format")
        if any(unicodedata.category(c) in {"Cc", "Cf", "Zl", "Zp"} for c in line):
            raise Rejection("control-character")
    tokens = _tokens(source)
    for index, item in enumerate(tokens):
        if item in FORBIDDEN:
            raise Rejection("restricted-token")
        if item in {"std", "core"}:
            if index + 2 >= len(tokens) or tokens[index + 1] != "::" or tokens[index + 2] not in MODULES:
                raise Rejection("module")
        if item == "#":
            _attribute(tokens, index, regression)
        if item == "!" and index and index + 1 < len(tokens):
            name = tokens[index - 1]
            if tokens[index + 1] in {"(", "[", "{"} and WORD.fullmatch(name):
                if name not in MACROS and name not in {"if", "while", "match", "return", "break", "in", "move"}:
                    raise Rejection("macro")
    return tokens


def test_names(tokens: list[str], thresholds: dict) -> list[str]:
    names = set()
    bodies = set()
    depth = 0
    for index, item in enumerate(tokens):
        depth += (item == "{") - (item == "}")
        if tokens[index:index + 4] != ["#", "[", "test", "]"]:
            continue
        head = tokens[index + 4:index + 9]
        if (depth or len(head) != 5 or head[0] != "fn" or not WORD.fullmatch(head[1])
                or head[2:] != ["(", ")", "{"]):
            raise Rejection("test-signature")
        name = head[1]
        if name in names:
            raise Rejection("test-name")
        names.add(name)
        begin = index + 9
        cursor, level = begin, 1
        while cursor < len(tokens) and level:
            level += (tokens[cursor] == "{") - (tokens[cursor] == "}")
            cursor += 1
        if level:
            raise Rejection("test-braces")
        body = tuple(tokens[begin:cursor - 1])
        if body in bodies:
            raise Rejection("test-duplicate")
        bodies.add(body)
        if not any(x in {"assert", "assert_eq", "assert_ne"} and y == "!" for x, y in zip(body, body[1:])):
            raise Rejection("test-assertion")
    if not thresholds["tests_min"] <= len(names) <= thresholds["tests_max"]:
        raise Rejection("test-count")
    return sorted(names)
