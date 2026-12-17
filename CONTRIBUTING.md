# Contributing to Safe-PDF

Thanks for your interest. Bug reports, failing PDFs, and pull requests are all welcome.

## Before you start

- Read [AGENTS.md](AGENTS.md). It holds the workspace rules CI enforces: no `unsafe`, no
  `unwrap`/`expect`/`panic!`, no unchecked indexing, errors propagated with `?`, flat module
  layout under each `src/`, and `///` docs on public items.
- Run the same checks CI runs:

  ```sh
  cargo test
  cargo clippy --workspace --all-targets --all-features -- -D warnings
  cargo fmt --all -- --check
  ```

## Good first issues

Browse issues labeled [good first issue](https://github.com/Velli20/safe-pdf/labels/good%20first%20issue)
for unit tests, small cleanups, and documentation tasks that do not require setting up the
conformance corpus.

Rendering is compared with PDFium on the PDFium and pdf.js test corpora on every push to `main`
(see <https://velli20.github.io/pdf-conformance/>). Each distinct failure cause has its own issue
with the `conformance` label, the failing pages, and a side-by-side image. These are self-contained
and a good place to start; the workflow for fixing one is in
[`.claude/skills/fix-conformance-issue/SKILL.md`](.claude/skills/fix-conformance-issue/SKILL.md).

To check a rendering change locally, render the page before and after:

```sh
cargo run -p safe-pdf --features skia -- render file.pdf out.png --page <N>
```

## Reporting a rendering bug

Open an issue with the PDF (or a minimal one that reproduces the problem), the page number, and
what you expected to see. A screenshot from another viewer helps.

## Pull requests

Every pull request is also sent to the conformance workflow, which comments when a document reads
better or worse than on the base commit. Please keep changes focused on one problem.
