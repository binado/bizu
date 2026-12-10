from os import PathLike

class Program:
    """The binary under test: the name console lines run, the executable and extra variables."""

    def __init__(self, name: str, bin: str | PathLike[str], env: list[tuple[str, str]]) -> None: ...

class Fixture:
    """A parsed fixture file. Raises ``ValueError`` if the file does not parse."""

    def __init__(self, path: str | PathLike[str], program: Program) -> None: ...
    @property
    def tests(self) -> list[tuple[list[str], int]]:
        """The heading path and line of each test."""
    def check(self, index: int) -> list[str]:
        """Runs one test and returns its mismatches, empty when it passes."""
    def bless(self, index: int) -> str:
        """Runs one test and returns the fixture text with its expected output rewritten."""
