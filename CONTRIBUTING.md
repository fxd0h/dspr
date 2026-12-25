# Contributing

Bug reports, results from other machines and pull requests are welcome.

## Before you write code

For a small mend, open a pull request. For a new function or a change of the interface, open an issue first and say what your program needs.

## Where code may come from

- Write from formulas, and name their source in the documentation.
- Do not send code or tables from a commercial sound engine or its SDK.
- Code from another free project needs a licence that fits GPL-3.0-only, and a line that says where it comes from.

## Checks

You need Rust 1.88 or later, Python 3 and a shell.

    ./check.sh            words, format, clippy, tests, examples
    ./check.sh --faults   also shows that the tests can fail

- Every effect has a fast and a plain form with the same bits. The plain form follows the formula in the documentation line by line.
- If the bits of a result change, `tests/every_machine.rs` fails. That is a change that users must hear of: write it into CHANGELOG.md.
- Nothing may allocate, lock or panic while sound is processed.
- Use no function of the system for numbers (`sin`, `exp`, `powf`), since they differ from system to system.
- A new test should fail without your change. Add the fault to `tools/faults.py`.
- If a change is about speed, give the times before and after, with the machine and the settings.
- Every file names its licence and the author in its first lines; `check.sh` looks for them.

## Licence

Your contribution is published under GPL-3.0-only, like the rest.

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
