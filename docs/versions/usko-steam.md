# The Steam client (`2613` layouts)

The Steam client names its tailed tables with the tail `_st` (`Item_Org_st.tbl`, CONV-060) and has the 2613 client's table layouts: every table below has the 2613 header, so `LaterLayouts::detect` reads it with the 2613 layouts (`ko2613.md`). The evidence below is the Steam client's own.

`convert` and `build` do not change for this client: they name it `usko-steam` by its fingerprint (CONV-065, Q-2135)
and read it as 1534, as before. Only the character studio reads the layouts below (CONV-070). Columns are numbered from 1; every
count below is of rows or columns, made on the data files alone.

## How the layouts are settled

Every table the studio reads is in the later container (51g §1.5), which the converter's table reader opens; each
table's column types come from its own header (51g §1.3). The layouts were then settled from the data alone, table
by table, against a 1534 client:

1. **Types.** A column can only take the place of a 1534 column of the same kind (integer, float or string).
2. **Alignment.** Rows of the same key in both clients are compared column by column. String cells are compared after
   folding ASCII case and `\` to `/`, as the converter folds file keys (CONV-010); the evidence gives the byte-for-byte
   count where folding changes it. A column takes a 1534 column when they agree on at least half the shared rows and
   on more rows than the 1534 column's most common value alone would, or on every row. Columns are first matched in
   order, taking the most columns and then the highest agreement, among 1534 columns that hold more than one value on
   the shared rows; between two matched columns, the others pair up by position when they pass the same test (this
   places columns that hold one value in both clients).
3. **Left out.** A column that passes for no 1534 column is left out, never guessed; the 1534 column it might have
   been then has no counterpart and reads as its type's zero. No column is matched by name or by anything outside the
   two clients' tables.
4. **Rows 1534 lacks** are read in the same layout: their columns are placed by type and position only.
5. **Types that differ.** An integer column whose type differs from the 1534 column's is converted to it; a value out
   of the 1534 type's range stops the read with an error.

The layouts are in `crates/cs-convert/src/version.rs` (`LaterLayouts`). The studio calls `ClientIndex::set_later`,
which rewrites each table into the 1534 layout once, so the converter's readers read it unchanged;
`ClientIndex::adapted_columns` names the 1534 columns a table lacks and the client's columns left out.

## How the client is told

`LaterLayouts::detect` tries the 1861, 2145 and 2613 layouts in that order and takes the first whose tables with a
layout other than 1534's all have that layout in the client, where the client holds them. The 2613 layouts differ
from 2145's in `Item_Org` only (41 columns); `Item_Ext` (56 columns) and `FX` (6 columns) are 2145's. A 1534 or 1.298
client matches none.

## Table layouts

| Table | Columns | 1534 columns | Reading |
| --- | --- | --- | --- |
| `Item_Org_st.tbl` | 41 | 39 | 1–3, 5–26 and 29–38 are 1534's. 4 (the description), 27 and 28 (the levels), 39 and 41 do not align and are left out; 40 is the skeletal-plug flag (below). 1534's 4, 27, 28 and 39 have no counterpart. |
| `Item_Ext_{0..44}_st.tbl` | 56 | 53 | 1–3 and 5–16 are 1534's; 18–30 are 1534's 17–29; 32–54 are 1534's 31–53, so 51g §1.5.1's grade column, 45, is 1534's 44. 4, 17, 31, 55 and 56 are left out; 1534's 4 and 30 have no counterpart. Tables 43 and 44 have no 1534 counterpart and are read in the same layout. |
| `UPC_DefaultLooks.tbl` | 38 | 38 | 1, 3–23, 26–27 and 29–38 are 1534's; 2, 24, 25 and 28 do not align. |
| `NewChrValue.tbl` | 20 | 20 | 1–8, 13 and 17–20 are 1534's; the starting items 9–12 and 14–16 do not align. |
| `FX.tbl` | 6 | 5 | 1, 3, 4 and 5 are 1534's; 4 is a `u32` here and an `i32` in 1534, and is converted. 2 (the description) and 6 are left out. |
| `Texts_st.tbl` | 2 | 2 | 1534's layout. |

`cs-convert inspect` reads one of these tables, by its header, in the layout above and adds a `layout` object
naming the layout set, the 1534 columns absent, the client's columns left out and its named columns. A table whose
header has 1534's layout (`NewChrValue.tbl` and `Texts` in every later client, and `FX.tbl` in 1861) cannot be told
from a 1534 table without the client, so `inspect` reads it as 1534's; the studio, which knows the client, reads it
in the layout above. A base, extension or effect table in no known layout stops `inspect` with a message naming the
table and its first column no known layout has (`CONV-070: data/item_org_us.tbl: column 42 (type 2) cannot be
settled: …`).

### The skill, item, quest and NPC tables (Q-2315)

51g §2.35A settles thirteen more tables. `convert` reads them in these layouts for a client it detects as a later
one (CONV-070); a column left out is never converted.

| Table | Columns | 1534 columns | Reading |
| --- | --- | --- | --- |
| `Skill_Magic_Main_st.tbl` | 38 | 33 | 1–19 are 1534's; 21–25 are 1534's 20–24; 27–35 are 1534's 25–33. 20, 26 and 36–38 are left out. |
| `Skill_Magic_1.tbl` | 14 | 12 | 1–11 are 1534's; 14 is 1534's 12. 12 and 13 are left out. |
| `Skill_Magic_4.tbl` | 27 | 26 | 1–26 are 1534's; 27 is left out. |
| `Cloak.tbl` | 10 | 7 | 1–7 are 1534's; 6 is an `i32` here and a `u32` in 1534, and is converted. 8–10 are left out. |
| `Item_Exchange_st.tbl` | 27 | 26 | 1–2 are 1534's; 4–27 are 1534's 3–26. 3 is left out. |
| `Quest_Monster_Exchange_st.tbl` | 37 | 21 | 1–2 are 1534's; 1534's 3–21 are 4, 6, 8, 10, 11, 13, 15, 17, 19, 20, 22, 24, 26, 28, 29, 31, 33, 35 and 37. The rest are left out. |
| `Set_Item_st.tbl` | 40 | 36 | 1–23 are 1534's; 28–40 are 1534's 24–36. 24–27 are left out. |
| `Quest_Helper_st.tbl` | 20 or 21 | 18 | 1–4 are 1534's; 1534's 5–18 are 6–19 (20 columns) or 7–20 (21 columns). 5, the 21-column table's 6, and the last are left out. |
| `Quest_Guide_st.tbl` | 7 | 6 | 1 is 1534's; 3–7 are 1534's 2–6. 2 is left out. |
| `NpcMopMap_Info_st.tbl` | 10 | 7 | 1–3 are 1534's; 5–8 are 1534's 4–7. 4, 9 and 10 are left out. |
| `NPC_Shout_st.tbl` | 6 | 2 | 1 is 1534's; 6 is 1534's 2. 2–5 are left out. |
| `Mob_st.tbl` | 6 | 4 | 1–4 are 1534's; 4 is a `u8` here and a `u32` in 1534, and is converted. 5 and 6 are left out. |
| `DisguiseRing_st.tbl` | 8 | 7 | 1–7 are 1534's; 8 is left out. |

What is made from them (CONV-070):

- **Skills.** All three skill tables are mapped as 1534's. Some values are new in these columns, and their meaning is
  unknown: `target_kind` 8 and 35–39, `first_detail_type` 10, `weapon_family` 254, 49 `buff_type` values and 94
  `class_page` values. A skill holding one keeps its row, name and icon, and can't be used, unless the server's row
  gives that value (MAP-481). The report counts these skills by column and value. `ko/later_unusable` lists them
  (skill, column, value), and both skill check rules refuse them first (Q-2317). A skill aimed at the ground or
  around the caster whose status effect has radius 0, with no server radius for it, loses that effect and is listed
  too, with column `radius` (Q-2318).
- **Items, `Mob` and `DisguiseRing`** are read as 1534's.
- **The quest tables** are `Quest_Helper`, `Quest_Guide`, `Quest_Monster_Exchange`, `Item_Exchange`,
  `NpcMopMap_Info` and `NPC_Shout`. They are written as `tables/ko/` tables only, and nothing else is written from
  them, because their numbers are the later server's, not 1534's. One line in the report says so.

`LaterLayouts::detect` takes either of the quest helper's widths.

### The plugs' tail (51b §5.7)

134 of this client's plugs hold a tail; its tables have the 2613 headers, and its quest helper is the 21-column `Quest_Helper.tbl`, read in place of the tailed table it lacks (Q-2298). The tail follows everything of 51b §5.2 and §5.4, and is read and checked:

- the version is 1, 2 or 3;
- version 2 and later hold eight placements;
- version 3 holds a second set of at most 64;
- every value is finite;
- nothing may follow the tail.

Only the plug's own placement is used. The report counts the plugs that hold a tail, and how many of them have
placements other than their own.

## Evidence

#### `Item_Org_st.tbl`

41 columns and 5278 rows; the 1534 table has 39 columns and 1401 rows; 1390 keys are in both.

| Columns (this client) | 1534 columns | Types | Agreement on shared rows, lowest to highest |
| --- | --- | --- | --- |
| 1 | 1 | u32 | 1390/1390 (100.0%) |
| 2 | 2 | u8 | 1390/1390 (100.0%) |
| 3 | 3 | s | 1027/1390 (73.9%); byte for byte, before folding: column 3 (999) |
| 5 | 5 | u32 | 1379/1390 (99.2%) |
| 6 | 6 | u8 | 1390/1390 (100.0%); column 6: one value in both clients, placed by type and position |
| 7–10 | 7–10 | 4×u32 | 1320/1390 (95.0%) (column 7) to 1390/1390 (100.0%) |
| 11–15 | 11–15 | 5×u8 | 1243/1390 (89.4%) (column 14) to 1390/1390 (100.0%) |
| 16–20 | 16–20 | 5×i16 | 1256/1390 (90.4%) (column 20) to 1390/1390 (100.0%) |
| 21–22 | 21–22 | 2×i32 | 1303/1390 (93.7%) (column 21) to 1390/1390 (100.0%) |
| 23 | 23 | i16 | 1385/1390 (99.6%) |
| 24 | 24 | u8 | 1368/1390 (98.4%) |
| 25–26 | 25–26 | 2×u32 | 1386/1390 (99.7%) (column 25) to 1387/1390 (99.8%) |
| 29–37 | 29–37 | 9×u8 | 1279/1390 (92.0%) (column 37) to 1390/1390 (100.0%) |
| 38 | 38 | i32 | 1390/1390 (100.0%) |

Left out (this client's columns):

- column 4 (s, 936 values on the shared rows): at best 241/1390 (17.3%), with 1534's column 4, no more than that column's most common value alone (662 rows)
- column 27 (i8, 5 values on the shared rows): at best 1326/1390 (95.4%), with 1534's column 6, no more than that column's most common value alone (1390 rows)
- column 28 (i8, 8 values on the shared rows): at best 323/1390 (23.2%), with 1534's column 17, no more than that column's most common value alone (725 rows)
- column 39 (i16): one value on all 1390 shared rows, so nothing to align
- column 40 (u32): one value on all 1390 shared rows, so nothing to align; it is kept as the skeletal-plug flag (below), not left out
- column 41 (u8, 2 values on the shared rows): at best 679/1390 (48.8%), with 1534's column 12, no more than that column's most common value alone (1379 rows)

1534 columns with no counterpart:

- column 4 (s, 509 values on the shared rows): at best 241/1390 (17.3%), with this client's column 4; its most common value alone gives 662 rows
- column 27 (i8, 56 values on the shared rows): at best 612/1390 (44.0%), with this client's column 20; its most common value alone gives 782 rows
- column 28 (i8, 7 values on the shared rows): at best 123/1390 (8.8%), with this client's column 28; its most common value alone gives 1308 rows
- column 39 (i16, 77 values on the shared rows): at best 1077/1390 (77.5%), with this client's column 6; its most common value alone gives 1077 rows

#### `Item_Ext_{n}_st.tbl`, tables 0–42 pooled

56 columns and 24508 rows; the 1534 table has 53 columns and 11450 rows; 11446 keys are in both.

| Columns (this client) | 1534 columns | Types | Agreement on shared rows, lowest to highest |
| --- | --- | --- | --- |
| 1 | 1 | u32 | 11446/11446 (100.0%) |
| 2 | 2 | s | 9046/11446 (79.0%); byte for byte, before folding: column 2 (8856) |
| 3 | 3 | u32 | 11416/11446 (99.7%) |
| 5–7 | 5–7 | 3×u32 | 11369/11446 (99.3%) (column 6) to 11436/11446 (99.9%) |
| 8 | 8 | u8 | 11445/11446 (100.0%) |
| 9–16 | 9–16 | 8×i16 | 11396/11446 (99.6%) (column 13) to 11446/11446 (100.0%) |
| 18–22 | 17–21 | 5×i16 | 11409/11446 (99.7%) (column 18) to 11411/11446 (99.7%) |
| 23–30 | 22–29 | 8×u8 | 11170/11446 (97.6%) (column 29) to 11446/11446 (100.0%) |
| 32–44 | 31–43 | 13×i16 | 11201/11446 (97.9%) (column 37) to 11359/11446 (99.2%) |
| 45–46 | 44–45 | 2×u32 | 11296/11446 (98.7%) (column 45) to 11446/11446 (100.0%); column 46: one value in both clients, placed by type and position |
| 47–54 | 46–53 | 8×i16 | 11446/11446 (100.0%); columns 47, 48, 49: one value in both clients, placed by type and position |

Left out (this client's columns):

- column 4 (s, 880 values on the shared rows): at best 2626/11446 (22.9%), with 1534's column 4, no more than that column's most common value alone (688 rows)
- column 17 (i16): one value on all 11446 shared rows, so nothing to align
- column 31 (u8, 7 values on the shared rows): at best 9717/11446 (84.9%), with 1534's column 30, no more than that column's most common value alone (10620 rows)
- column 55 (u8): one value on all 11446 shared rows, so nothing to align
- column 56 (i16, 31 values on the shared rows): at best 9946/11446 (86.9%), with 1534's column 45, no more than that column's most common value alone (11446 rows)

1534 columns with no counterpart:

- column 4 (s, 1046 values on the shared rows): at best 2626/11446 (22.9%), with this client's column 4; its most common value alone gives 688 rows
- column 30 (u8, 3 values on the shared rows): at best 10620/11446 (92.8%), with this client's column 17; its most common value alone gives 10620 rows

#### `UPC_DefaultLooks.tbl`

38 columns and 10 rows; the 1534 table has 38 columns and 8 rows; 8 keys are in both.

| Columns (this client) | 1534 columns | Types | Agreement on shared rows, lowest to highest |
| --- | --- | --- | --- |
| 1 | 1 | u32 | 8/8 (100.0%) |
| 3–17 | 3–17 | 15×s | 7/8 (87.5%) (column 10) to 8/8 (100.0%); columns 11, 12, 13, 14, 15, 16, 17: one value in both clients, placed by type and position |
| 18–23 | 18–23 | 6×i32 | 8/8 (100.0%); columns 18, 19, 20, 21, 22, 23: one value in both clients, placed by type and position |
| 26–27 | 26–27 | 2×i32 | 8/8 (100.0%) |
| 29–35 | 29–35 | 7×i32 | 8/8 (100.0%); columns 29, 30, 31, 32, 33, 34, 35: one value in both clients, placed by type and position |
| 36–38 | 36–38 | 3×u8 | 8/8 (100.0%); columns 36, 37, 38: one value in both clients, placed by type and position |

Left out (this client's columns):

- column 2 (s, 8 values on the shared rows): equals no 1534 column on any shared row
- column 24 (i32, 3 values on the shared rows): equals no 1534 column on any shared row
- column 25 (i32, 3 values on the shared rows): equals no 1534 column on any shared row
- column 28 (i32, 7 values on the shared rows): equals no 1534 column on any shared row

1534 columns with no counterpart:

- column 2 (s, 8 values on the shared rows): equals no column of this client on any shared row
- column 24 (i32, one value on the shared rows): equals no column of this client on any shared row
- column 25 (i32, one value on the shared rows): equals no column of this client on any shared row
- column 28 (i32, 3 values on the shared rows): equals no column of this client on any shared row

#### `NewChrValue.tbl`

20 columns and 17 rows; the 1534 table has 20 columns and 15 rows; 15 keys are in both.

| Columns (this client) | 1534 columns | Types | Agreement on shared rows, lowest to highest |
| --- | --- | --- | --- |
| 1 | 1 | u32 | 15/15 (100.0%) |
| 2 | 2 | s | 15/15 (100.0%) |
| 3–8 | 3–8 | 6×i32 | 15/15 (100.0%); columns 7, 8: one value in both clients, placed by type and position |
| 13 | 13 | u32 | 15/15 (100.0%); column 13: one value in both clients, placed by type and position |
| 17–20 | 17–20 | 4×u32 | 15/15 (100.0%); columns 17, 18, 19, 20: one value in both clients, placed by type and position |

Left out (this client's columns):

- column 9 (u32, 7 values on the shared rows): at best 1/15 (6.7%), with 1534's column 9, no more than that column's most common value alone (2 rows)
- column 10 (u32, 4 values on the shared rows): at best 8/15 (53.3%), with 1534's column 13, no more than that column's most common value alone (15 rows)
- column 11 (u32, 4 values on the shared rows): equals no 1534 column on any shared row
- column 12 (u32, 4 values on the shared rows): equals no 1534 column on any shared row
- column 14 (u32, 4 values on the shared rows): equals no 1534 column on any shared row
- column 15 (u32, 4 values on the shared rows): equals no 1534 column on any shared row
- column 16 (u32, 4 values on the shared rows): equals no 1534 column on any shared row

1534 columns with no counterpart:

- column 9 (u32, 13 values on the shared rows): at best 1/15 (6.7%), with this client's column 9; its most common value alone gives 2 rows
- column 10 (u32, 7 values on the shared rows): at best 9/15 (60.0%), with this client's column 13; its most common value alone gives 9 rows
- column 11 (u32, 4 values on the shared rows): equals no column of this client on any shared row
- column 12 (u32, 4 values on the shared rows): equals no column of this client on any shared row
- column 14 (u32, 4 values on the shared rows): equals no column of this client on any shared row
- column 15 (u32, 4 values on the shared rows): equals no column of this client on any shared row
- column 16 (u32, one value on the shared rows): at best 15/15 (100.0%), with this client's column 13; its most common value alone gives 15 rows

#### `FX.tbl`

6 columns and 1103 rows; the 1534 table has 5 columns and 558 rows; 557 keys are in both.

| Columns (this client) | 1534 columns | Types | Agreement on shared rows, lowest to highest |
| --- | --- | --- | --- |
| 1 | 1 | u32 | 557/557 (100.0%) |
| 3 | 3 | s | 548/557 (98.4%); byte for byte, before folding: column 3 (0) |
| 4 | 4 | u32 | 550/557 (98.7%) |
| 5 | 5 | u8 | 557/557 (100.0%) |

Left out (this client's columns):

- column 2 (s): one value on all 557 shared rows, so nothing to align
- column 6 (u8, 2 values on the shared rows): at best 541/557 (97.1%), with 1534's column 5, no more than that column's most common value alone (544 rows)

1534 columns with no counterpart:

- column 2 (s, 237 values on the shared rows): at best 248/557 (44.5%), with this client's column 2; its most common value alone gives 248 rows

#### `Texts_st.tbl`

2 columns and 4694 rows; the 1534 table has 2 columns and 2013 rows; 2013 keys are in both.

| Columns (this client) | 1534 columns | Types | Agreement on shared rows, lowest to highest |
| --- | --- | --- | --- |
| 1 | 1 | u32 | 2013/2013 (100.0%) |
| 2 | 2 | s | 1846/2013 (91.7%); byte for byte, before folding: column 2 (1841) |

## The skeletal-plug flag

`Item_Org_st.tbl` column 40 (`u32`) is 51b §5.6's skeletal-plug flag. 1534 has no column it could align with,
and on the shared rows it holds one value, so it is settled by its type and position and named by the spec: it is
read with `ClientIndex::later_column` and `version::SKELETAL_PLUG`, and `inspect` lists it under
`layout.columns_named`. Of the 5278 rows, 128 hold 1 and the rest 0; for 112 of them a
`.n3chrplug` file in the client (55 in all) carries the digits of the row's model number (column 7). Column 41 (`u8`) holds 1 on 1,840 rows; it aligns with no 1534 column and is left out.

A flagged item's `.n3chrplug` converts to a skeletal plug, `<stem>.skeletal.csplug` (plug 4, CHR-035): its joint,
placement, trail and embedded effect mesh as a rigid plug's, the inner `.n3chr` it names (read through its split
ranges; what follows them is not read) as its character, and 51b §5.6's clip map from the wearer's clip. A package
holding one records plug 4; any other keeps plug 3. A flagged item whose `.n3chrplug` the client lacks draws nothing,
as in the stock client; the Character tab names the missing file. A variant that overrides a flagged item's model stays a skeletal
plug, of the `.n3chrplug` that names its own model, none meaning nothing drawn (51b §5.6, Q-1873).

## Upgrade paths

Against 51g §1.5.1, in this client's rows:

- Reverse rows (attribute, column 8, 11 or 12) hold grades 1–30 in column 45 on tables 24–41, except table 28,
  whose attribute-12 rows include grade 0.
- Reverse rows also lie outside tables 24–41: table 0 (5 rows, attribute 12, grade 15), table 22 (7 rows, attribute
  11, grades 1–7) and table 44 (120 rows of attribute 11, 201 of attribute 12, grades 1–30).
- Tables 0–21 hold attributes 0–6, 8 and 9 besides the normal grades' 4 and 5.
- The extension key N ÷ 10⁹ × 1000 + N mod 1000 finds rows 1501, 1510 and 1600 of table 33 for 1110532501,
  1110532510 and 1110532600, and row 1510 of table 9 for 1110432510; N mod 1000 alone would find other rows (501,
  510 and 600 of table 33, which exist) or none (510 of table 9).

## Clip tables

Of the client's 489 `.n3anim` files outside its packs, 2 read with 51b §3.2's layout and 475 are framed (51b §5.6) and
read: each clip's frame is 51b §5.6's (the 16-byte magic, a big-endian plain length, whole blocks of the table
container's block stage, 51g §1.5), and these are the counts 51b §5.6 states (Q-1873). 12 files read as neither: they hold text, not
clip tables, and are skipped and counted (Q-1873).

## Not read

- **`ChrTypePartItem.tbl`** (6 columns `u32 s i32 u8 u8 u8`, 121 rows) has no 1534 counterpart, so no column can be
  aligned; it is not used yet, and the equipment slots stay 1534's (51g §1.5.1).
- **`NPC_Looks.tbl`** (39 columns: 1534's 38 align, the 39th is new) is not one of CONV-070's tables.

How each of its files differs from 1534, and what a `convert` run does with it today, is catalogued in
[steam-era.md](steam-era.md).
