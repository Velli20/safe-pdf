# Security Policy

## Supported versions

Security fixes are applied to the latest release of safe-pdf and to the `main` branch. Older releases do not receive security updates, so please upgrade before reporting an issue that may already be fixed.

## Reporting a vulnerability

Please do not report security vulnerabilities through public GitHub issues.

Instead, report them privately to the maintainer, [@Velli20](https://github.com/Velli20). If GitHub private vulnerability reporting is enabled for this repository, use the "Report a vulnerability" option under the Security tab, as that keeps the report private until a fix is ready.

A useful report includes:

- A description of the vulnerability and its impact
- The safe-pdf version or commit affected
- A minimal PDF or input that reproduces the issue, if you can share one safely
- Any suggested fix or mitigation

Please remove real credentials, tokens, and other secrets from anything you share.

## What to expect

The maintainer will acknowledge your report, investigate, and work on a fix. Please allow a reasonable opportunity to release a fix before disclosing the issue publicly. Reporters who act in good faith will be credited unless they prefer to remain anonymous.

## Threat model

safe-pdf reads and renders PDF files, which are untrusted input. A malicious or malformed PDF should not be able to:

- Crash the process in a way that corrupts memory or escapes safe Rust abstractions
- Read or write files outside the paths the user asked it to use
- Execute embedded JavaScript or launch external programs
- Exhaust memory or CPU without bound through crafted objects, streams, or page content

In scope for security reports: memory safety issues, panics or hangs triggered by crafted PDFs, incorrect handling of encrypted or signed documents that leaks protected content, and any path where document content can affect the host system beyond rendering.

Out of scope: rendering differences from other PDF readers, missing PDF features, and documents that are merely large or slow within reasonable limits. Those are still welcome as regular issues.
