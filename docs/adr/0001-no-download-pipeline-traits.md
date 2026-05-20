# Don't extract download pipeline into traits

`download_one` is a 90-line function with 6 sequential I/O steps (fetch
URL, determine filename, download audio, fetch lyrics, download cover,
embed metadata). The orchestration logic is strictly linear — no
branching, no conditional steps, no retry loops in the sequencing
itself.

We considered extracting the steps behind a trait-based seam
(`AudioFetcher`, `LyricFetcher`, `CoverFetcher`, `MetadataEmbedder`)
to make the pipeline unit-testable. We rejected it: 4 traits with 1
real adapter each are hypothetical seams, not real ones. The pure
functions involved (filename sanitization, LRC timestamp stripping,
MIME detection) are already tested in `file.rs` and `metadata.rs`.
The I/O risks that actually cause bugs — network interruption,
streaming errors, disk-full — can't be reproduced by stubs anyway.

Revisit this if: a second platform adapter arrives, orchestration
branches get complex (resume, transcode), or offline CI testing
becomes a hard requirement. Until then, an integration test against
the real API is more valuable than unit tests with stubs.
