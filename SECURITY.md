# Security policy

PHPR is in early development; only the latest `main` is supported.

## Reporting a vulnerability

Please **do not open a public issue**. Report vulnerabilities through a
[private security advisory](https://github.com/pfitzer/PHPR/security/advisories/new). Include the
affected version or commit, steps to reproduce and the impact. You can expect an acknowledgement
within a few days.

## Scope

In scope: the PHPR application and the code in this repository, for example unsafe handling of
project files, path traversal, command execution through project configuration, and credential
handling. Out of scope: vulnerabilities in third-party dependencies that are already tracked by
RustSec (CI runs `cargo deny` against the advisory database) unless PHPR uses them in a vulnerable way.
