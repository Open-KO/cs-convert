//! The two small notations of the studio's data files: name patterns and table layouts.

use ko_formats::tbl::Column;

/// Every name a pattern stands for, in order: `{a,b}` is each alternative, `{m..n}` each number from m to n.
pub(crate) fn names(pattern: &str) -> Result<Vec<String>, String> {
    let Some(open) = pattern.find('{') else {
        if pattern.contains('}') {
            return Err(format!("{pattern:?}: unmatched }}"));
        }
        return Ok(vec![pattern.to_owned()]);
    };
    let close = pattern[open..]
        .find('}')
        .map(|offset| open + offset)
        .ok_or_else(|| format!("{pattern:?}: unmatched {{"))?;
    let group = &pattern[open + 1..close];
    let alternatives: Vec<String> = match group.split_once("..") {
        Some((first, last)) => {
            let bad = || format!("{pattern:?}: bad range {{{group}}}");
            let first: u32 = first.parse().map_err(|_| bad())?;
            let last: u32 = last.parse().map_err(|_| bad())?;
            if first > last {
                return Err(bad());
            }
            (first..=last).map(|number| number.to_string()).collect()
        }
        None => group.split(',').map(str::to_owned).collect(),
    };
    if alternatives
        .iter()
        .any(|alternative| alternative.is_empty() || alternative.contains('{'))
    {
        return Err(format!("{pattern:?}: bad group {{{group}}}"));
    }
    let mut names = Vec::new();
    for alternative in alternatives {
        names.extend(self::names(&format!(
            "{}{alternative}{}",
            &pattern[..open],
            &pattern[close + 1..]
        ))?);
    }
    Ok(names)
}

/// A table layout in 51g §2.1's notation: `u32 s 4×u32 10×(u32 i32)`.
pub(crate) fn layout(text: &str) -> Result<Vec<Column>, String> {
    let mut columns = Vec::new();
    let rest = parse_layout(text, &mut columns).map_err(|reason| format!("{text:?}: {reason}"))?;
    if !rest.trim().is_empty() {
        return Err(format!("{text:?}: unmatched )"));
    }
    Ok(columns)
}

/// Parses items until the end or a `)`, returning the text from there.
fn parse_layout<'a>(mut text: &'a str, columns: &mut Vec<Column>) -> Result<&'a str, String> {
    loop {
        text = text.trim_start();
        if text.is_empty() || text.starts_with(')') {
            return Ok(text);
        }
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        let count = if digits > 0 && text[digits..].starts_with('×') {
            let count: usize = text[..digits].parse().map_err(|_| "bad count")?;
            text = &text[digits + '×'.len_utf8()..];
            count
        } else {
            1
        };
        let mut item = Vec::new();
        if let Some(group) = text.strip_prefix('(') {
            text = parse_layout(group, &mut item)?;
            text = text.strip_prefix(')').ok_or("unmatched (")?;
        } else {
            let end = text.find([' ', ')']).unwrap_or(text.len());
            item.push(column(&text[..end])?);
            text = &text[end..];
        }
        for _ in 0..count {
            columns.extend_from_slice(&item);
        }
    }
}

fn column(name: &str) -> Result<Column, String> {
    Ok(match name {
        "i8" => Column::I8,
        "u8" => Column::U8,
        "i16" => Column::I16,
        "u16" => Column::U16,
        "i32" => Column::I32,
        "u32" => Column::U32,
        "s" => Column::String,
        "f32" => Column::F32,
        "f64" => Column::F64,
        "i64" => Column::I64,
        other => return Err(format!("unknown column type {other:?}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_expand_lists_and_ranges() {
        assert_eq!(names("data/a.tbl").unwrap(), ["data/a.tbl"]);
        assert_eq!(
            names("x/{ka,el}_{0..2}.n3light").unwrap(),
            [
                "x/ka_0.n3light",
                "x/ka_1.n3light",
                "x/ka_2.n3light",
                "x/el_0.n3light",
                "x/el_1.n3light",
                "x/el_2.n3light"
            ]
        );
        for bad in ["a{b", "a}b", "a{}b", "a{2..1}", "a{x..2}", "a{b,}"] {
            assert!(names(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn layouts_follow_the_table_list_notation() {
        use Column::*;
        assert_eq!(layout("u32 s").unwrap(), [U32, String]);
        assert_eq!(
            layout("u32 2×(u32 i32) 2×u8").unwrap(),
            [U32, U32, I32, U32, I32, U8, U8]
        );
        assert_eq!(layout("u32 225×s").unwrap().len(), 226);
        for bad in ["u32 x", "u32 (u8", "u32 u8)", "u32 2×"] {
            assert!(layout(bad).is_err(), "{bad}");
        }
    }
}
