import os
import textwrap

import pytest

pytest_plugins = ["pytester"]

INI = """
[pytest]
bizu_files = fixtures/*.md
bizu_program = echo
"""

PASSING = """
# Greeting

```console
$ echo hello
```

`stdout`:

```text
hello
```
"""

FAILING = """
# Greeting

```console
$ echo goodbye
```

`stdout`:

```text
hello
```
"""


def fixture(pytester: pytest.Pytester, name: str, text: str) -> None:
    path = pytester.path / "fixtures" / name
    path.parent.mkdir(exist_ok=True)
    path.write_text(textwrap.dedent(text).lstrip())


@pytest.fixture
def project(pytester: pytest.Pytester) -> pytest.Pytester:
    pytester.makeini(INI)
    return pytester


def test_sections_pass_and_fail(project: pytest.Pytester) -> None:
    fixture(project, "good.md", PASSING)
    fixture(project, "bad.md", FAILING)
    result = project.runpytest("-v")
    result.assert_outcomes(passed=1, failed=1)
    result.stdout.fnmatch_lines(["*bad.md::Greeting FAILED*", "*good.md::Greeting PASSED*"])
    result.stdout.fnmatch_lines(
        [
            "bad.md:1: bad.md - Greeting",
            "stdout mismatch:",
            "-hello",
            "+goodbye",
        ]
    )


def test_nested_sections_are_named_by_heading_path(project: pytest.Pytester) -> None:
    fixture(
        project,
        "nested.md",
        """
        # Outer

        ## Inner

        ```console
        $ echo
        ```

        `stdout`:

        ```text


        ```
        """,
    )
    result = project.runpytest("--collect-only", "-q")
    result.stdout.fnmatch_lines(["fixtures/nested.md::Outer - Inner"])


def test_keyword_selects_sections(project: pytest.Pytester) -> None:
    fixture(project, "two.md", PASSING + FAILING.replace("# Greeting", "# Farewell"))
    project.runpytest("-k", "Greeting").assert_outcomes(passed=1, deselected=1)


def test_update_rewrites_expected_output(project: pytest.Pytester) -> None:
    fixture(project, "bad.md", FAILING)
    project.runpytest("--bizu-update").assert_outcomes(passed=1)
    assert "goodbye" in (project.path / "fixtures" / "bad.md").read_text()
    project.runpytest().assert_outcomes(passed=1)


def test_parse_errors_fail_collection(project: pytest.Pytester) -> None:
    fixture(project, "broken.md", "# A\n\n```console\n$ cat\n```\n")
    result = project.runpytest()
    result.assert_outcomes(errors=1)
    assert "line 3: the command must be `[NAME=VALUE ...] echo <args>`" in result.stdout.str()


def test_env_reaches_the_command(pytester: pytest.Pytester) -> None:
    pytester.makeini(INI.replace("echo", "sh") + "bizu_env = GREETING=hi\n")
    fixture(
        pytester,
        "env.md",
        """
        # Env

        ```console
        $ sh -c 'echo "$GREETING"'
        ```

        `stdout`:

        ```text
        hi
        ```
        """,
    )
    pytester.runpytest().assert_outcomes(passed=1)


def test_unknown_program_is_a_usage_error(pytester: pytest.Pytester) -> None:
    pytester.makeini(INI.replace("echo", "no-such-program-for-bizu-test"))
    fixture(pytester, "good.md", PASSING)
    result = pytester.runpytest()
    assert result.ret == pytest.ExitCode.USAGE_ERROR
    result.stderr.fnmatch_lines(["*'no-such-program-for-bizu-test' is not on PATH*"])


def test_other_markdown_is_ignored(project: pytest.Pytester) -> None:
    (project.path / "README.md").write_text("# Not a fixture\n\n```console\n$ cat\n```\n")
    result = project.runpytest()
    assert result.ret == pytest.ExitCode.NO_TESTS_COLLECTED


def test_program_found_through_a_relative_path_entry(
    project: pytest.Pytester, monkeypatch: pytest.MonkeyPatch
) -> None:
    script = project.path / "bin" / "greet"
    script.parent.mkdir()
    script.write_text("#!/bin/sh\necho hello\n")
    script.chmod(0o755)
    project.makeini(INI.replace("echo", "greet"))
    fixture(project, "good.md", PASSING.replace("$ echo hello", "$ greet"))
    monkeypatch.setenv("PATH", f"bin:{os.environ['PATH']}")
    project.runpytest().assert_outcomes(passed=1)
