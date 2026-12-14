# ko-formats

Readers for Knight Online client and server data formats, written from the specs in `crescentsiege/spec`
(51a–51g). Apache-2.0 OR MIT, like the rest of the workspace.

## Provenance of `src/later.rs`

`src/later.rs` reads the later clients' encryption (Q-1846). It is self-contained: the rest of the crate uses it only
through `later::` calls in `tbl.rs`, and `cs-convert` calls it when it opens a texture.

- **Version 7 textures (51a §1.11, 50 CONV-015).** No key ships. The converter finds the key at conversion time:
  it is derived from a string in the user's own client program (`Launcher.exe`), and the source holds only the
  SHA-256 of the derived key, to recognise it. A test checks that no tracked file yields that key.
- **The 1861+ table container (51g §1.5).** Its magic, key string and derivation states were first published by
  the MIT-licensed [`ThiagQPie/ko-tbl-decrypt`](https://github.com/ThiagQPie/ko-tbl-decrypt) (commit
  `bbc8dd2e`), and `co3moz/ko-tbl-reader` matches them. 51g §1.5 states them, and this module was written
  from that section. The DES rounds, E, P, PC-2, the shift schedule and the S-boxes are FIPS 46-3's.
