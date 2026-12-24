//! Column types and decoded values.
//!
//! Type ids are the system type ids of the catalog (`xtype`). Storage: integers are little-endian two's
//! complement; `real` and `float` are IEEE 754 single and double precision, little-endian; `decimal` and `numeric`
//! are a sign byte (1 positive, 0 negative) followed by the little-endian scaled magnitude (5, 9, 13 or 17 bytes in
//! all); `datetime` is the 1/300-second tick count since midnight then the day count since 1900-01-01, both 4-byte
//! little-endian; `smalldatetime` is the minute count then the day count, both 2-byte; `money` is the value in
//! units of 1/10,000 as a signed little-endian 8-byte integer; `smallmoney` is a signed 4-byte count of 1/10,000
//! units; `bit` columns share bytes, one bit each at the catalog's bit position.

use std::fmt;

use crate::error::{Error, Result};

/// A column's storage type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SqlType {
    Bit,
    TinyInt,
    SmallInt,
    Int,
    BigInt,
    Real,
    Float,
    Decimal,
    Numeric,
    Money,
    SmallMoney,
    DateTime,
    SmallDateTime,
    Char,
    VarChar,
    Text,
    NChar,
    NVarChar,
    NText,
    Binary,
    VarBinary,
    Image,
    UniqueIdentifier,
    Timestamp,
    /// A type id this reader does not decode; its columns are listed but a table using one cannot be read.
    Other(u8),
}

impl SqlType {
    pub fn from_xtype(xtype: u8) -> Self {
        match xtype {
            34 => Self::Image,
            35 => Self::Text,
            36 => Self::UniqueIdentifier,
            48 => Self::TinyInt,
            52 => Self::SmallInt,
            56 => Self::Int,
            58 => Self::SmallDateTime,
            59 => Self::Real,
            60 => Self::Money,
            61 => Self::DateTime,
            62 => Self::Float,
            99 => Self::NText,
            104 => Self::Bit,
            106 => Self::Decimal,
            108 => Self::Numeric,
            122 => Self::SmallMoney,
            127 => Self::BigInt,
            165 => Self::VarBinary,
            167 => Self::VarChar,
            173 => Self::Binary,
            175 => Self::Char,
            189 => Self::Timestamp,
            231 => Self::NVarChar,
            239 => Self::NChar,
            other => Self::Other(other),
        }
    }

    /// The type's SQL name.
    pub fn name(self) -> String {
        match self {
            Self::Bit => "bit".into(),
            Self::TinyInt => "tinyint".into(),
            Self::SmallInt => "smallint".into(),
            Self::Int => "int".into(),
            Self::BigInt => "bigint".into(),
            Self::Real => "real".into(),
            Self::Float => "float".into(),
            Self::Decimal => "decimal".into(),
            Self::Numeric => "numeric".into(),
            Self::Money => "money".into(),
            Self::SmallMoney => "smallmoney".into(),
            Self::DateTime => "datetime".into(),
            Self::SmallDateTime => "smalldatetime".into(),
            Self::Char => "char".into(),
            Self::VarChar => "varchar".into(),
            Self::Text => "text".into(),
            Self::NChar => "nchar".into(),
            Self::NVarChar => "nvarchar".into(),
            Self::NText => "ntext".into(),
            Self::Binary => "binary".into(),
            Self::VarBinary => "varbinary".into(),
            Self::Image => "image".into(),
            Self::UniqueIdentifier => "uniqueidentifier".into(),
            Self::Timestamp => "timestamp".into(),
            Self::Other(id) => format!("type {id}"),
        }
    }

    /// Whether values live off-row behind a 16-byte text pointer.
    pub fn is_lob(self) -> bool {
        matches!(self, Self::Text | Self::NText | Self::Image)
    }

    /// Whether the column holds text in the collation's code page (as stored bytes).
    pub fn is_code_page_text(self) -> bool {
        matches!(self, Self::Char | Self::VarChar | Self::Text)
    }

    /// Whether the column holds UTF-16 text.
    pub fn is_unicode_text(self) -> bool {
        matches!(self, Self::NChar | Self::NVarChar | Self::NText)
    }
}

/// One decoded cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bit(bool),
    Int(i64),
    Real(f32),
    Float(f64),
    /// `negative`, the magnitude and the scale: the value is ±magnitude × 10^−scale.
    Decimal {
        negative: bool,
        magnitude: u128,
        scale: u8,
    },
    /// Money in units of 1/10,000.
    Money(i64),
    /// Days since 1900-01-01 and 1/300-second ticks since midnight.
    DateTime {
        days: i32,
        ticks: u32,
    },
    /// Days since 1900-01-01 and minutes since midnight.
    SmallDateTime {
        days: u16,
        minutes: u16,
    },
    /// Text in a code page, as stored (`char`, `varchar`, `text`).
    Text(Vec<u8>),
    /// UTF-16 text, decoded (`nchar`, `nvarchar`, `ntext`).
    Unicode(String),
    Binary(Vec<u8>),
    Guid([u8; 16]),
}

fn exact<const N: usize>(bytes: &[u8], what: &str) -> Result<[u8; N]> {
    bytes
        .try_into()
        .map_err(|_| Error::malformed(format!("{what}: {} bytes, expected {N}", bytes.len())))
}

/// Decodes a fixed-size or in-row value of `ty` from its bytes (not bit, not LOB pointers).
pub(crate) fn decode(ty: SqlType, scale: u8, bytes: &[u8]) -> Result<Value> {
    let name = ty.name();
    Ok(match ty {
        SqlType::TinyInt => Value::Int(i64::from(exact::<1>(bytes, &name)?[0])),
        SqlType::SmallInt => Value::Int(i64::from(i16::from_le_bytes(exact(bytes, &name)?))),
        SqlType::Int => Value::Int(i64::from(i32::from_le_bytes(exact(bytes, &name)?))),
        SqlType::BigInt => Value::Int(i64::from_le_bytes(exact(bytes, &name)?)),
        SqlType::Real => Value::Real(f32::from_le_bytes(exact(bytes, &name)?)),
        SqlType::Float => Value::Float(f64::from_le_bytes(exact(bytes, &name)?)),
        SqlType::Decimal | SqlType::Numeric => {
            if !matches!(bytes.len(), 5 | 9 | 13 | 17) {
                return Err(Error::malformed(format!("{name}: {} bytes", bytes.len())));
            }
            let negative = match bytes[0] {
                1 => false,
                0 => true,
                other => return Err(Error::malformed(format!("{name}: sign byte {other}"))),
            };
            let mut magnitude = [0u8; 16];
            magnitude[..bytes.len() - 1].copy_from_slice(&bytes[1..]);
            Value::Decimal {
                negative,
                magnitude: u128::from_le_bytes(magnitude),
                scale,
            }
        }
        SqlType::Money => Value::Money(i64::from_le_bytes(exact(bytes, &name)?)),
        SqlType::SmallMoney => Value::Money(i64::from(i32::from_le_bytes(exact(bytes, &name)?))),
        SqlType::DateTime => {
            let b: [u8; 8] = exact(bytes, &name)?;
            let ticks = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let days = i32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            if ticks >= 300 * 86_400 {
                return Err(Error::malformed(format!("datetime: tick count {ticks}")));
            }
            Value::DateTime { days, ticks }
        }
        SqlType::SmallDateTime => {
            let b: [u8; 4] = exact(bytes, &name)?;
            let minutes = u16::from_le_bytes([b[0], b[1]]);
            let days = u16::from_le_bytes([b[2], b[3]]);
            if minutes >= 1440 {
                return Err(Error::malformed(format!("smalldatetime: minute count {minutes}")));
            }
            Value::SmallDateTime { days, minutes }
        }
        SqlType::Char | SqlType::VarChar | SqlType::Text => Value::Text(bytes.to_vec()),
        SqlType::NChar | SqlType::NVarChar | SqlType::NText => {
            if !bytes.len().is_multiple_of(2) {
                return Err(Error::malformed(format!(
                    "{name}: odd byte count {}",
                    bytes.len()
                )));
            }
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            Value::Unicode(
                String::from_utf16(&units)
                    .map_err(|_| Error::malformed(format!("{name}: invalid UTF-16")))?,
            )
        }
        SqlType::Binary | SqlType::VarBinary | SqlType::Image | SqlType::Timestamp => {
            Value::Binary(bytes.to_vec())
        }
        SqlType::UniqueIdentifier => Value::Guid(exact(bytes, &name)?),
        SqlType::Bit | SqlType::Other(_) => {
            return Err(Error::unsupported(format!(
                "cannot decode a {name} value from bytes"
            )));
        }
    })
}

/// Civil date from a day count since 1900-01-01 (proleptic Gregorian).
fn civil(days_since_1900: i64) -> (i64, u32, u32) {
    // The 400-year-era algorithm on the day count since 1970-01-01 (1900-01-01 is 25,567 days before it).
    let z = days_since_1900 - 25_567 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

impl fmt::Display for Value {
    /// A plain text form: integers in decimal; reals in the shortest form that reads back to the same value, with
    /// `.0` on whole numbers; decimals and money exact;
    /// dates as `YYYY-MM-DD HH:MM:SS.mmm` (milliseconds rounded as SQL Server shows them); binary as `0x` and
    /// upper-case hex. Code-page text is shown lossily as Latin-1 (callers that need its bytes use them directly).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => Ok(()),
            Value::Bit(b) => write!(f, "{}", u8::from(*b)),
            Value::Int(v) => write!(f, "{v}"),
            // Whole numbers keep a ".0" so they still read as reals.
            Value::Real(v) if v.fract() == 0.0 && v.abs() < 1e7 => write!(f, "{v:.1}"),
            Value::Real(v) => write!(f, "{v}"),
            Value::Float(v) if v.fract() == 0.0 && v.abs() < 1e15 => write!(f, "{v:.1}"),
            Value::Float(v) => write!(f, "{v}"),
            Value::Decimal {
                negative,
                magnitude,
                scale,
            } => {
                let digits = magnitude.to_string();
                let scale = usize::from(*scale);
                let sign = if *negative && *magnitude != 0 { "-" } else { "" };
                if scale == 0 {
                    write!(f, "{sign}{digits}")
                } else {
                    let padded = format!("{digits:0>width$}", width = scale + 1);
                    let (int, frac) = padded.split_at(padded.len() - scale);
                    write!(f, "{sign}{int}.{frac}")
                }
            }
            Value::Money(units) => {
                let sign = if *units < 0 { "-" } else { "" };
                let abs = units.unsigned_abs();
                write!(f, "{sign}{}.{:04}", abs / 10_000, abs % 10_000)
            }
            Value::DateTime { days, ticks } => {
                let (y, m, d) = civil(i64::from(*days));
                let seconds = ticks / 300;
                let millis = ((ticks % 300) * 10 + 1) / 3;
                write!(
                    f,
                    "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}.{millis:03}",
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60
                )
            }
            Value::SmallDateTime { days, minutes } => {
                let (y, m, d) = civil(i64::from(*days));
                write!(
                    f,
                    "{y:04}-{m:02}-{d:02} {:02}:{:02}:00",
                    minutes / 60,
                    minutes % 60
                )
            }
            Value::Text(bytes) => {
                for &b in bytes {
                    write!(f, "{}", b as char)?;
                }
                Ok(())
            }
            Value::Unicode(s) => f.write_str(s),
            Value::Binary(bytes) => {
                f.write_str("0x")?;
                for b in bytes {
                    write!(f, "{b:02X}")?;
                }
                Ok(())
            }
            Value::Guid(g) => {
                let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
                let d2 = u16::from_le_bytes([g[4], g[5]]);
                let d3 = u16::from_le_bytes([g[6], g[7]]);
                write!(f, "{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-", g[8], g[9])?;
                for b in &g[10..] {
                    write!(f, "{b:02X}")?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (1900, 1, 1));
        assert_eq!(civil(59), (1900, 3, 1)); // 1900 is not a leap year
        assert_eq!(civil(36_523), (1999, 12, 31));
        assert_eq!(civil(36_524), (2000, 1, 1));
        assert_eq!(civil(-1), (1899, 12, 31));
        // February, and the last days of a four-year cycle and of a leap year.
        for (days, date) in [
            (31, (1900, 2, 1)),
            (58, (1900, 2, 28)),
            (36_583, (2000, 2, 29)),
            (37_984, (2003, 12, 31)),
            (38_044, (2004, 2, 29)),
            (38_350, (2004, 12, 31)),
            (72_743, (2099, 3, 1)),
            (-53_690, (1753, 1, 1)),
        ] {
            assert_eq!(civil(days), date, "{days}");
        }
    }

    #[test]
    fn names_and_text_kinds() {
        assert_eq!(SqlType::Int.name(), "int");
        assert_eq!(SqlType::from_xtype(250).name(), "type 250");
        assert!(SqlType::VarChar.is_code_page_text());
        assert!(!SqlType::NChar.is_code_page_text());
        assert!(SqlType::NVarChar.is_unicode_text());
        assert!(!SqlType::VarChar.is_unicode_text());
    }

    #[test]
    fn whole_reals_keep_a_point_below_their_exact_range() {
        assert_eq!(Value::Real(3.0).to_string(), "3.0");
        assert_eq!(Value::Real(1.25).to_string(), "1.25");
        assert_eq!(Value::Real(1e7).to_string(), "10000000");
        assert_eq!(Value::Real(9_999_999.0).to_string(), "9999999.0");
        assert_eq!(Value::Float(1.25).to_string(), "1.25");
        assert_eq!(Value::Float(1e15).to_string(), "1000000000000000");
        assert_eq!(Value::Float(4.0).to_string(), "4.0");
        assert_eq!(Value::Money(0).to_string(), "0.0000");
        assert_eq!(Value::Money(-12_345).to_string(), "-1.2345");
    }

    #[test]
    fn formats() {
        assert_eq!(
            Value::Decimal {
                negative: true,
                magnitude: 12_345,
                scale: 2
            }
            .to_string(),
            "-123.45"
        );
        assert_eq!(
            Value::Decimal {
                negative: false,
                magnitude: 5,
                scale: 3
            }
            .to_string(),
            "0.005"
        );
        assert_eq!(Value::Money(-12_345).to_string(), "-1.2345");
        assert_eq!(
            Value::DateTime {
                days: 36_524,
                ticks: 300 * 3661 + 2
            }
            .to_string(),
            "2000-01-01 01:01:01.007"
        );
        assert_eq!(
            Value::SmallDateTime { days: 1, minutes: 61 }.to_string(),
            "1900-01-02 01:01:00"
        );
        assert_eq!(Value::Float(1.5).to_string(), "1.5");
        assert_eq!(Value::Float(2.0).to_string(), "2.0");
        assert_eq!(Value::Real(-3.0).to_string(), "-3.0");
        assert_eq!(Value::Float(0.00005).to_string(), "0.00005");
        assert_eq!(Value::Binary(vec![0xab, 1]).to_string(), "0xAB01");
    }

    #[test]
    fn decodes_scalars() {
        assert_eq!(
            decode(SqlType::SmallInt, 0, &(-2i16).to_le_bytes()).unwrap(),
            Value::Int(-2)
        );
        assert_eq!(decode(SqlType::TinyInt, 0, &[200]).unwrap(), Value::Int(200));
        assert_eq!(
            decode(SqlType::BigInt, 0, &(-7i64).to_le_bytes()).unwrap(),
            Value::Int(-7)
        );
        assert_eq!(
            decode(SqlType::Real, 0, &2.5f32.to_le_bytes()).unwrap(),
            Value::Real(2.5)
        );
        assert_eq!(
            decode(SqlType::Decimal, 4, &[0, 0x39, 0x30, 0, 0]).unwrap(),
            Value::Decimal {
                negative: true,
                magnitude: 12_345,
                scale: 4
            }
        );
        // The published example: 4513.19 is stored as 7C A8 B0 02 00 00 00 00, and -4513.19 as 84 57 4F FD FF FF FF FF.
        assert_eq!(
            decode(SqlType::Money, 0, &[0x7c, 0xa8, 0xb0, 0x02, 0, 0, 0, 0]).unwrap(),
            Value::Money(45_131_900)
        );
        assert_eq!(
            decode(
                SqlType::Money,
                0,
                &[0x84, 0x57, 0x4f, 0xfd, 0xff, 0xff, 0xff, 0xff]
            )
            .unwrap(),
            Value::Money(-45_131_900)
        );
        assert_eq!(
            decode(SqlType::SmallMoney, 0, &[0x84, 0x57, 0x4f, 0xfd]).unwrap(),
            Value::Money(-45_131_900)
        );
        assert_eq!(
            decode(SqlType::Money, 0, &(-10_000i64).to_le_bytes()).unwrap(),
            Value::Money(-10_000)
        );
        assert_eq!(
            decode(SqlType::SmallMoney, 0, &25_000i32.to_le_bytes()).unwrap(),
            Value::Money(25_000)
        );
        assert_eq!(
            decode(SqlType::NVarChar, 0, &[b'A', 0, 0x5c, 0xd5]).unwrap(),
            Value::Unicode("A\u{d55c}".into())
        );
        assert!(decode(SqlType::Decimal, 0, &[2, 0, 0, 0, 0]).is_err());
        assert!(decode(SqlType::DateTime, 0, &[0xff; 8]).is_err());
        assert!(decode(SqlType::Int, 0, &[1, 2]).is_err());
        assert!(decode(SqlType::NVarChar, 0, &[1]).is_err());
    }
}
