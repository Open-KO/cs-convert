# Converter decisions

- The report records the run options: `--all`, `--strict`, `--only`, whether
  `--server` was supplied, and the stock-behaviour options
  (`--ko-scroll-resurrection`, `--ko-continuance`, `--ko-pvp-everywhere`).
  Jobs and host-specific command-line paths are omitted from the report.
- `--only` limits initial roots and output kinds. Traversal still loads
  dependencies declared by selected roots. `--all` adds eligible files to the
  work list and the unused list continues to reflect reachability from the
  selected roots. A dependency-only source that emits no assets counts as
  skipped. Strict read failure leaves the unused list incomplete and sets
  `stopped_early`.
- The input map indexes regular files and classifies forbidden and ignored files
  from their names. Directory and file symlinks are excluded. The open path
  checks containment again against the indexed spelling. The client tree is
  expected to stay read-only for the duration of the run.
- Parse results are integrated in sorted rounds (each round holds the files the
  previous one referenced) and conversion results in sorted source order.
  Independent jobs can run concurrently within each batch. On a strict
  failure, already started peers may finish and the report ends at the first
  failed result in that order.
- The package descriptor uses the converter's version and the name `ko1534.base`.
  Exact asset IDs are used in `[kinds]` for assets without a built-in kind and
  in `[roles]` for assets with a non-default role. The converter stages the
  package and report under the output root before publishing. A strict failure
  publishes the report alone.
- Every converted asset passes its kind's validator (the engine's `cs-formats`
  validator where one exists) before the package takes it (CONV-023). An asset
  whose kind has no validator is refused.
- The CP949 decoder uses the Windows-949 repertoire provided by
  `encoding_rs` as EUC-KR and returns a typed error on malformed sequences.
  Format readers control the byte count and any format-specific fallback.

## Defaults where the requirements are open

- CONV-010 and CONV-012 leave absolute references outside the supplied client
  tree underspecified for a read-only converter. The index treats them as
  missing and resolves absolute references under the indexed root.
- When several files share one case-insensitive path, the converter does not
  pick one: index construction reports an input error for such collisions and
  for filenames that cannot be represented as portable paths.
- MAP-001 gives no transliteration rule for names outside PKG-010's ASCII
  grammar. The engine's `AssetId` rejects these IDs and the converter reports
  the source failure.
- `cs-convert verify` returns 0 when every check passes, 1 when a check fails
  or verification cannot complete, and 2 when the client or output folder
  cannot be opened.
