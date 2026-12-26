# Rendering report checklist

Use this checklist when reporting a PDF rendering problem or reviewing a rendering change. It helps separate document features from viewer settings and platform differences.

## Document details

- Record the page number and page size where the problem appears.
- Note fonts, images, annotations, forms, or transparency used on the page.
- State whether the file is encrypted or password protected.
- Share a reduced or synthetic file where possible.

## Rendering details

- Record the safe-pdf version or commit and the operating system.
- Note zoom level, rotation, and display scaling.
- Describe missing, clipped, shifted, or incorrectly coloured content.
- Compare with the expected result and name the reference viewer if used.

## Reproduction

- Give the smallest steps that show the problem.
- State whether the problem happens on every page or only one page.
- Note any error, warning, or panic message exactly as shown.
- Remove private text and metadata from shared examples.

## Verification

- Recheck the affected page after the fix at more than one zoom level.
- Check nearby pages for regressions.
- Confirm that text selection, links, and annotations still behave as expected.
