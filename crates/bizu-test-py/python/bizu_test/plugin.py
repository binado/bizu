"""Collects bizu-test fixtures as pytest tests. Each section with a console block is one item."""

from __future__ import annotations

import shutil
from pathlib import Path

import pytest

from ._bizu_test import Fixture, Program

_program_key = pytest.StashKey[Program]()


def pytest_addoption(parser: pytest.Parser) -> None:
    parser.addini(
        "bizu_files",
        "Glob patterns of bizu-test fixtures, matched from the right of each path",
        type="linelist",
        default=[],
    )
    parser.addini("bizu_program", "The program that console lines run")
    parser.addini(
        "bizu_bin",
        "The executable to run, relative to the rootdir; default: bizu_program on PATH",
    )
    parser.addini(
        "bizu_env", "NAME=VALUE variables set for every command", type="linelist", default=[]
    )
    parser.addoption(
        "--bizu-update",
        action="store_true",
        help="Rewrite the expected stdout and stderr of bizu-test fixtures to match.",
    )


def pytest_collect_file(file_path: Path, parent: pytest.Collector) -> BizuFile | None:
    patterns = parent.config.getini("bizu_files")
    if any(file_path.match(pattern) for pattern in patterns):
        return BizuFile.from_parent(parent, path=file_path)
    return None


def pytest_configure(config: pytest.Config) -> None:
    if not config.getini("bizu_files"):
        return
    name = config.getini("bizu_program")
    if not name:
        raise pytest.UsageError("bizu_files is set, so bizu_program must be too")
    bin_setting = config.getini("bizu_bin")
    found = config.rootpath / bin_setting if bin_setting else shutil.which(name)
    if found is None:
        raise pytest.UsageError(f"bizu_program {name!r} is not on PATH; set bizu_bin")
    # Commands run in a temporary directory, where a path found through a relative PATH
    # entry would no longer resolve.
    bin_path = Path(found).absolute()
    env = []
    for pair in config.getini("bizu_env"):
        key, sep, value = pair.partition("=")
        if not sep:
            raise pytest.UsageError(f"bizu_env entry {pair!r} is not NAME=VALUE")
        env.append((key, value))
    config.stash[_program_key] = Program(name, bin_path, env)


class BizuFile(pytest.File):
    def collect(self):
        program = self.config.stash[_program_key]
        try:
            fixture = Fixture(self.path, program)
        except ValueError as error:
            raise self.CollectError(str(error)) from None
        for index, (headings, line) in enumerate(fixture.tests):
            yield BizuItem.from_parent(
                self, name=" - ".join(headings), fixture=fixture, index=index, line=line
            )


class Mismatch(Exception):
    """The command's output or exit code differs from the fixture."""


class BizuItem(pytest.Item):
    def __init__(self, *, fixture: Fixture, index: int, line: int, **kwargs) -> None:
        super().__init__(**kwargs)
        self.fixture = fixture
        self.index = index
        self.line = line

    def runtest(self) -> None:
        if self.config.getoption("bizu_update"):
            # Earlier items may have rewritten the file, so bless against what is on disk.
            fresh = Fixture(self.path, self.config.stash[_program_key])
            text = fresh.bless(self.index).encode()
            if text != self.path.read_bytes():
                self.path.write_bytes(text)
            return
        failures = self.fixture.check(self.index)
        if failures:
            raise Mismatch("\n\n".join(failures))

    def repr_failure(self, excinfo, style=None):
        if isinstance(excinfo.value, Mismatch):
            return str(excinfo.value)
        return super().repr_failure(excinfo, style)

    def reportinfo(self):
        return self.path, self.line - 1, self.name
