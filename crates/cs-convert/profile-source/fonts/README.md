# ko1534 font sources

- Liberation Sans 2.1.5 ships the regular, bold, italic and bold-italic faces
  from the upstream TTF release archive, with its SIL Open Font License 1.1.
  [Liberation Fonts 2.1.5 release](https://github.com/liberationfonts/liberation-fonts/releases/tag/2.1.5)
- Nanum Gothic ships the regular and bold faces from the Google Fonts
  distribution, with its SIL Open Font License 1.1.
  [Nanum Gothic distribution](https://github.com/google/fonts/tree/38f49ace70adb7c6cfa5953562eba3fd59a01cb7/ofl/nanumgothic)
- DejaVu Sans 2.37 ships its regular and bold faces in `dejavu-sans/`, with their
  licence (Bitstream Vera and Arev; the DejaVu changes are in the public domain).
  [DejaVu Fonts](https://dejavu-fonts.github.io/)
- `cs-sans-wide/` is "CS Sans Wide", made from those two faces by the converter's
  `profile/fonts/wide.rs` for the 2613 look (KOP-030, Q-2585): the advances of the
  characters 32 to 126 of a Verdana-metric face, from the published width tables of the
  `anafanafo` project (MIT, as given in the specification's 51f §2.3), each glyph moved
  sideways by half the change of its advance, new vertical metrics and new names. Its
  licence text, `licence.txt`, is the source's. The oblique faces are the engine's slant of these.
  [anafanafo](https://github.com/metabolize/anafanafo)
