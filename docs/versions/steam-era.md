# The Steam era: what differs from 1534

This page catalogues how the clients after 1534 differ from the 1534 client, file by file, and what a `convert` run
of each does today. It is the groundwork for reading them; nothing here adds a reader. Five clients were compared with
a 1534 client: 1705, 1861, 2145, 2613 and the US Steam client. Every comparison was made on the data files alone: file
lists, table column types and row counts, layout file contents, and a client-only `convert --all` run of each client
from the same converter build. Executables are listed by the index and never opened.

The studio already reads the item and look tables of 1861, 2145, 2613 and Steam (CONV-070, `LaterLayouts`); their
layouts and evidence are in [ko1861.md](ko1861.md), [ko2145.md](ko2145.md), [ko2613.md](ko2613.md) and
[usko-steam.md](usko-steam.md). `convert` does not use those layouts: it reads every client below as 1534.

## Summary

| Client | Detected as | `convert` today |
| --- | --- | --- |
| 1705 | `ko1705`, read as 1534 | 64 errors: 49 tables in other column layouts (43 of them `Item_Ext`, and its UI table), 4 zones, 4 effects, 2 sounds and one item plug. No window registry, so no front end. |
| 1861 | `ko1861`, read as 1534 | 112 errors: 54 tables in other column layouts (43 of them `Item_Ext`; its `Item_Org` has 1534's 39 columns but a `u8` last column where 1534 has an `i16`, a type error under KOP-010), 24 effects, 15 sounds, 8 effect plugs, 4 zones and one item plug. No window registry. |
| 2145 | `ko2145`, read as 1534 | 202 errors: 60 tables (its UI and zone tables among them), 16 of 46 zones, 36 effects, 55 item plugs, 13 effect plugs, 6 shapes, 5 skies. |
| 2613 | `ko2613`, read as 1534 | 360 errors: 62 tables (its UI and zone tables among them), 44 of 56 zones and 33 version 7 colour maps, 47 effects, 136 item plugs, 14 effect plugs, 6 shapes, 5 skies. |
| Steam | `usko-steam`, read as 1534 | 363 errors: as 2613, with 43 of 55 zones and 2 skins more. |

No later client gets a window registry: each one's UI table has more columns than 1534's 226 (1705 249, 1861 270,
2145 315, 2613 and Steam 376), so the UI table, and with it the front end and HUD, fail as a whole (CONV-056).

## Version detection

| What | Differs | Read today | Needed |
| --- | --- | --- | --- |
| Fingerprint | each has its own (CONV-065, Q-2135): `ko1705`, `ko1861`, `ko2145`, `ko2613`, `usko-steam` | yes: each is named, read as 1534, and the report says so | the layouts, for `convert` to read each as itself |
| Language tail | 1705 to 2613 `_us`; Steam `_st` | yes: the tail is found per client | none |
| Table container | 1534's, or the later container (51g §1.5) | yes: the table reader opens both | none |

The table shapes alone tell the five apart. `Item_Org` and `Item_Ext` have these column counts:

| Client | `Item_Org` | `Item_Ext_{n}` | Other marks |
| --- | --- | --- | --- |
| 1534 | 39 | 53 | `UIs` 226 columns |
| 1705 | 38 | 54 | `UIs` 249 |
| 1861 | 39 (last a `u8`) | 55 | `UIs` 270; `NPC_Looks` 39 |
| 2145 | 40 | 56 | `UIs` 315; `Zones` 27; the first client with packs (`fx`, `item`, `object`, `ui`) |
| 2613 | 41 | 56 | `UIs` 376; `Zones` 28; adds a sound pack (`snd`) |
| Steam | 41 | 56 | as 2613, with the `_st` tail |

The fingerprints name these three tables with their exact column types (`UIs` as well). 2613's names its untailed
`Item_Ext_0`, which Steam lacks, as a stock name would read Steam's `_st` table. A table in the later container is
read whole to find its header. `LaterLayouts::detect`, which the studio uses, tells 1861, 2145 and 2613 apart from
`Item_Org` and `Item_Ext` alone.

## Tables (`Data/*.tbl`)

Column counts are given against 1534's; where only the types differ the count is the same. Rows are counted, never
printed.

| Client | Table files | Same layout as 1534 | Other layout | Not in 1534 | 1534's missing |
| --- | --- | --- | --- | --- | --- |
| 1705 | 111 | 44 | 52 | 11 | 3 |
| 1861 | 125 | 41 | 55 | 20 | 3 |
| 2145 | 231 | 36 | 60 | 106 | 3 |
| 2613 | 254 | 33 | 63 | 126 | 3 |
| Steam | 162 | 32 | 63 | 59 | 4 |

Counts are by table name with the language tail folded; several later clients ship a table both with and without
the tail (for example `Item_Exchange` and `Item_Exchange_us`), counted once. The three 1534 tables every later client
lacks are `Exchange_Quest`, `Help` and `Quest_Content`; Steam also lacks `MON`.

The tables in another layout, beyond the 43 `Item_Ext` tables (54, 55 or 56 columns against 53):

| Table | 1534 | 1705 | 1861 | 2145 | 2613 | Steam |
| --- | --- | --- | --- | --- | --- | --- |
| `Item_Org` | 39 | 38 | 39 (types) | 40 | 41 | 41 |
| `Item_Exchange` | 26 | 27 | 27 | 27 | 27 | 27 |
| `UIs` | 226 | 249 | 270 | 315 | 376 | 376 |
| `Skill_Magic_Main` | 33 | 34 | 34 | 37 | 38 | 38 |
| `Skill_Magic_1` | 12 | 14 | 14 | 14 | 14 | 14 |
| `Skill_Magic_4` | 26 | 27 | 27 | 27 | 27 | 27 |
| `Skill_Magic_5` | 5 | 5 | 5 | 4 | 4 | 4 |
| `NpcMopMap_info` | 7 | 8 | 10 | 10 | 10 | 10 |
| `Quest_Helper` | 18 | 18 (types) | 20 | 20 | 20 | 21 |
| `Player_experience` | 2 | 2 (types) | 2 (types) | 2 (types) | 2 (types) | 2 (types) |
| `NPC_Looks` | 38 | 38 | 39 | 39 | 39 | 39 |
| `NPC_Shout` | 2 | 2 | 6 | 6 | 6 | 6 |
| `Set_Item` | 36 | 36 | 38 | 38 | 40 | 40 |
| `Cloak` | 7 | 7 | 7 | 10 | 10 | 10 |
| `FX` | 5 | 5 | 5 | 6 | 6 | 6 |
| `Mob` | 4 | 4 | 4 | 5 | 6 | 6 |
| `Zones` | 25 | 25 | 25 | 27 | 28 | 28 |
| `DisguiseRing` | 7 | 7 | 7 | 7 | 8 | 8 |
| `Quest_Guide` | 6 | 6 | 6 | 6 | 7 | 7 |
| `Quest_Monster_Exchange` | 21 | 21 | 21 | 21 | 37 | 37 |

**Tables that do not open.** `Slander` opens in no client, 1534 included (its header gives a negative table count);
the converter does not read it. 2613's and Steam's `modify` table has a header column count the reader rejects.
Every other table opens.

## Containers and encrypted files

| What | Clients | Read today |
| --- | --- | --- |
| Packs (`fx.hdr`, `item.hdr`, `object.hdr`, `ui.hdr`; 2613 and Steam also `snd.hdr`) | 2145 (form A), 2613 and Steam (form B) | yes: every pack opens and its entries are indexed (CONV-016) |
| Version 7 textures in packs and folders | 2613 and Steam (about 6,000 each) | decoded by the later texture module, as merged |
| Version 7 terrain colour maps (`.tct`) | 2613 and Steam, 33 zones each | found, not decoded: each zone's terrain fails |
| `.dxt` files holding a TGA image | all five | 4 per client, reported as unreadable by the stock loader (MAP-024) |
| Executables | all five (8 to 21 files) | listed by the index, never opened |

## Layout files (`UI/*.uif`)

The later clients keep their layouts in `UI` (loose in 1705 and 1861, in `ui.hdr` from 2145), not `UI_US`.

| Client | Layout files | Identical to 1534's | Same name, other contents | Not in 1534 | 1534's missing |
| --- | --- | --- | --- | --- | --- |
| 1705 | 311 | 91 | 187 | 33 | 0 |
| 1861 | 338 | 84 | 194 | 60 | 0 |
| 2145 | 792 | 84 | 194 | 514 | 0 |
| 2613 | 956 | 84 | 194 | 678 | 0 |
| Steam | 951 | 83 | 194 | 674 | 1 (`char_select.uif`) |

Every layout file reads from its folder or pack. None is converted, as no client gets a window registry (above).

## The window table (`UIs`)

[`later-uis-columns.tsv`](later-uis-columns.tsv) aligns each later client's window table with 1534's, column by
column (Q-2135). It is catalogue data only: no client reads it yet. Columns are numbered as 51h numbers them, with
column 0 the row key, so a client's table holds columns 1 to its count less one. Each cell gives the layout's stem: the
file name in lower case, without its folder or `.uif`. Where the nation 1 and nation 2 rows differ, it gives both, as
`nation 1 / nation 2`. `-` marks a column the client lacks. `(withheld)` marks a stem holding a withdrawn word:
column 10 in every client, column 322 in 2613 and column 321 in Steam (2613's 322 by place).

Two stems are taken as the same window when they match after dropping the `co_`, `ka_`, `el_` or `re_` prefix and the
`_us` or `_st` tail. From 2145 the files lose the tail, and many take the `re_` prefix.

| Client | Window columns | 1534's window in place | Of those, one stem where 1534 has one per nation | Another stem in a 1534 column | Columns after 1534's |
| --- | --- | --- | --- | --- | --- |
| 1705 | 1–248 | 225 of 225 | 0 | none | 23 (226–248) |
| 1861 | 1–269 | 224 | 0 | 5 | 44 (226–269) |
| 2145 | 1–314 | 221 | 4 | 5, 55, 79, 110 | 89 (226–314) |
| 2613 | 1–375 | 218 | 6 | 5, 30, 55, 79, 91, 110, 186 | 150 (226–375) |
| Steam | 1–375 | 218 | 6 | as 2613 | 150 (226–375) |

- In 2613 and Steam, column 30's stem differs from 1534's only by underscores, and column 186's only by one
  final letter. They may be the same windows renamed; that is left to the spec.
- The other columns in that list hold another window. None of 1534's windows from columns 5, 55, 79, 91 and 110
  appears in any other column of a later client.
- Each later client keeps the one before it, column by column, except:
  - 1861 changes 1705's column 5.
  - 2145 changes 1861's columns 55, 79, 110 and 267–269.
  - 2613 changes 2145's columns 30, 91, 186, 239 and 296–314.
  - Steam changes 2613's columns 315–330. Elsewhere Steam differs from 2613 only in prefixes (columns 41, 44 and
    189) and in one tail (column 338, `_st` for `_us`).

## Models, effects, zones and skies

Kinds with failures in a client-only run (converted of found):

| Kind | 1705 | 1861 | 2145 | 2613 | Steam |
| --- | --- | --- | --- | --- | --- |
| `fxb` effects | 677/681 (4 failed) | 804/828 (24) | 1088/1124 (36) | 1226/1273 (47) | 1235/1286 (51) |
| `gtd` terrain | 27/37 (4) | 28/38 (4) | 24/46 (16) | 6/56 (44) | 6/55 (43) |
| `tct` colour maps | 0/37 | 0/38 | 0/46 | 0/55 (33) | 0/54 (33) |
| `n3cplug` item plugs | 274/312 (1) | 302/341 (1) | 341/433 (55) | 279/452 (136) | 279/451 (135) |
| `n3fxplug` effect plugs | 73/73 | 97/105 (8) | 188/201 (13) | 253/267 (14) | 254/268 (14) |
| `n3shape` shapes | 726/741 | 930/945 | 1863/1884 (6) | 2207/2228 (6) | 2125/2146 (6) |
| `n3sky` skies | 5/5 | 5/5 | 64/69 (5) | 64/69 (5) | 64/69 (5) |
| `n3cpart` parts | 2315/2345 | 2837/2867 | 3668/3702 (4) | 3970/4004 (4) | 3917/3951 (4) |
| `n3cskin` skins | 193/193 | 210/210 | 237/237 | 247/247 | 249/251 (2) |
| textures | 11111/11175 (2) | 12338/12402 (2) | 15789/15853 (2) | 17881/17947 (4) | 17797/17863 (4) |
| sounds | 348/352 (2) | 457/474 (15) | 1/1 | 1/1 | 1/1 |

What fails, by reason:

- **Terrain.** 1705's rivers have vertex counts that are not whole rows of four, and one water texture name does not
  read. From 2145 the terrain also has trailing bytes after the 1534 layout, ponds whose rows are not whole, and,
  from 2613, sample counts and tile counts outside 1534's ranges; 2613 and Steam add the 33 version 7 colour maps.
  A probe of 2613's zones found the extended layouts these need.
- **Item plugs** from 2145: trailing mesh, material or character bytes after the 1534 layout.
- **Effects** from 2145: a camera-pull value outside the range the format allows, and 5 effects whose mesh part
  shapes are not in the client.
- **Effect plugs** from 2145: plugs with no bundle entry that loads, and one with a zero direction.
- **Shapes**: 6 shapes with no drawable part. **Skies**: 5 skies whose change sizes are outside a viewport fraction.
- **Skins and parts**: from 2145, 4 parts are over the engine's influence-set limit; Steam's 2 failed skins have
  trailing character bytes, as the item plugs do.
- **Sounds** in 1705 and 1861: WAV files whose RIFF size or chunk padding is wrong, and in 1861 also 6 with a PCM
  sample width the reader does not take.
- **Clan symbols**: every later client ships both `symbol.bmp` and `symbol.tga`, which give one asset ID (CONV-020).

## Needed

Reading these clients in full needs, in order of reach:

1. The table layouts above for `convert`, as `LaterLayouts` gives them to the studio, and 1705's.
2. A window table per client (`UIs` at 249 to 376 columns), the first step to any front end or HUD. The
   alignment above is the draft its numbers come from.
3. The later terrain layouts, and the version 7 colour maps.
4. The later item-plug, effect, sky and effect-plug fields.

