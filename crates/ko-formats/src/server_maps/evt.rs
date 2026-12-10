//! Stock zone event script reader (`.evt`, 51k §2.3, 51r §3.1 and §8, SVD-116).

use std::{collections::BTreeSet, error, fmt};

use crate::text::decode_cp949;

/// Maximum accepted `.evt` file size (16 MiB).
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Room for one stored line (51r §3.1). The stock buffer overflows past it; this reader refuses such a line.
pub const MAX_LINE_BYTES: usize = 4096;

/// Parsed stock zone event script (`.evt`, 51k §2.3, 51r §3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evt {
    /// Events in file order.
    pub events: Vec<EvtEvent>,
    /// Number of comment lines (starting with `;` or `/`).
    pub comment_count: usize,
}

impl Evt {
    /// Parse and check one `.evt` script from raw bytes (CP949, SVD-101).
    pub fn from_slice(bytes: &[u8]) -> Result<Self, EvtError> {
        read_evt(bytes)
    }

    /// Look up an event by number.
    pub fn event(&self, id: i32) -> Option<&EvtEvent> {
        self.events.iter().find(|event| event.id == id)
    }
}

/// One `EVENT ... END` block (51k §2.3, 51r §3.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvtEvent {
    pub id: i32,
    /// 1-based line number of the `EVENT` line.
    pub line: usize,
    /// `A` condition lines in file order.
    pub conditions: Vec<EvtStatement>,
    /// `E` action lines in file order.
    pub actions: Vec<EvtStatement>,
    /// Whether the event was closed by an `END` line (`false` if EOF closed it, 51r §3.1).
    pub closed: bool,
}

/// One condition (`A`) or action (`E`) statement inside an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvtStatement {
    /// 1-based line number in the `.evt` file.
    pub line: usize,
    pub verb: String,
    /// Whitespace-separated parameter tokens following the verb.
    ///
    /// Per 51r §3.1 and §8, `;` is not a token separator: trailing comments separated
    /// by spaces appear as extra tokens after a verb's fixed parameters.
    pub args: Vec<String>,
}

impl EvtStatement {
    /// Read parameter `index` using 51r §3.1's integer rule: optional sign and decimal
    /// digits stopping at the first other character; missing or non-numeric tokens read as `0`.
    pub fn arg_i32(&self, index: usize) -> i32 {
        self.args.get(index).map_or(0, |token| parse_evt_int(token))
    }
}

/// Validation failures that cause the stock server to reject the whole `.evt` file
/// (51k §2.3, 51r §3.1 and §8, SVD-116).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvtCheckError {
    /// An `EVENT` line appeared while another event was already open (51r §3.1, §8).
    NestedEvent {
        line: usize,
        open_event: i32,
        new_event: i32,
    },
    /// An event number appeared more than once in the file (51k §2.3, 51r §3.1).
    DuplicateEvent { line: usize, event_id: i32 },
    /// An `A`, `E`, or `END` line appeared outside any open event (51k §2.3, 51r §3.1).
    LineOutsideEvent { line: usize, kind: &'static str },
}

impl fmt::Display for EvtCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NestedEvent {
                line,
                open_event,
                new_event,
            } => write!(
                f,
                "line {line}: EVENT {new_event} started while EVENT {open_event} is still open"
            ),
            Self::DuplicateEvent { line, event_id } => {
                write!(f, "line {line}: duplicate EVENT number {event_id}")
            }
            Self::LineOutsideEvent { line, kind } => {
                write!(f, "line {line}: {kind} line outside an event")
            }
        }
    }
}

impl error::Error for EvtCheckError {}

/// Errors returned by [`read_evt`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvtError {
    InputTooLarge { len: usize, limit: usize },
    InvalidCp949,
    LineTooLong { line: usize, limit: usize },
    CheckFailed(EvtCheckError),
}

impl fmt::Display for EvtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputTooLarge { len, limit } => {
                write!(f, "EVT input size {len} exceeds limit {limit}")
            }
            Self::InvalidCp949 => write!(f, "invalid CP949 text in EVT file"),
            Self::LineTooLong { line, limit } => {
                write!(f, "line {line}: stored line exceeds {limit} bytes")
            }
            Self::CheckFailed(check) => write!(f, "EVT check failed: {check}"),
        }
    }
}

impl error::Error for EvtError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::CheckFailed(check) => Some(check),
            _ => None,
        }
    }
}

/// Parse an integer token under 51r §3.1's rule: optional sign and leading ASCII decimal digits,
/// stopping at the first other character; a token with no leading digits reads as `0`.
pub fn parse_evt_int(token: &str) -> i32 {
    let bytes = token.as_bytes();
    let (negative, rest) = match bytes.first() {
        Some(b'-') => (true, &bytes[1..]),
        Some(b'+') => (false, &bytes[1..]),
        _ => (false, bytes),
    };
    let mut value: i64 = 0;
    let mut saw_digit = false;
    for &byte in rest {
        if !byte.is_ascii_digit() {
            break;
        }
        saw_digit = true;
        value = value.saturating_mul(10).saturating_add(i64::from(byte - b'0'));
    }
    if !saw_digit {
        return 0;
    }
    if negative {
        (-value).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    } else {
        value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

/// Split a script into the lines the stock reader processes (51r §3.1): bytes are read one by one; CR and LF are
/// not stored; a line ends at LF or at the end of the file and is processed only when it stored more than one
/// byte, otherwise its byte stays stored and joins the next line. Each line carries the 1-based number of the file
/// line where its first stored byte is.
fn stock_lines(bytes: &[u8]) -> Result<Vec<(usize, Vec<u8>)>, EvtError> {
    let mut lines = Vec::new();
    let mut stored = Vec::new();
    let mut start = 1;
    let mut line_no = 1;
    for &byte in bytes {
        match byte {
            b'\r' => {}
            b'\n' => {
                if stored.len() > 1 {
                    lines.push((start, std::mem::take(&mut stored)));
                }
                line_no += 1;
            }
            _ => {
                if stored.is_empty() {
                    start = line_no;
                }
                if stored.len() == MAX_LINE_BYTES {
                    return Err(EvtError::LineTooLong {
                        line: start,
                        limit: MAX_LINE_BYTES,
                    });
                }
                stored.push(byte);
            }
        }
    }
    if stored.len() > 1 {
        lines.push((start, stored));
    }
    Ok(lines)
}

/// Parse and check a stock `.evt` script (51k §2.3, 51r §3.1 and §8, SVD-116).
pub fn read_evt(bytes: &[u8]) -> Result<Evt, EvtError> {
    if bytes.len() > MAX_BYTES {
        return Err(EvtError::InputTooLarge {
            len: bytes.len(),
            limit: MAX_BYTES,
        });
    }
    let mut events = Vec::new();
    let mut seen_ids = BTreeSet::new();
    let mut current: Option<EvtEvent> = None;
    let mut comment_count = 0usize;

    for (line_no, raw_line) in stock_lines(bytes)? {
        let line = decode_cp949(&raw_line).map_err(|_| EvtError::InvalidCp949)?;
        let line: &str = &line;
        // 51k §2.3, 51r §3.1: a line whose first byte is `;` or `/` is a comment.
        if matches!(line.as_bytes().first(), Some(b';' | b'/')) {
            comment_count += 1;
            continue;
        }
        // 51r §3.1: split on spaces and tabs only.
        let mut tokens = line.split([' ', '\t']).filter(|token| !token.is_empty());
        let Some(kind) = tokens.next() else {
            continue;
        };
        match kind {
            "EVENT" => {
                let id = tokens.next().map_or(0, parse_evt_int);
                if let Some(open) = &current {
                    return Err(EvtError::CheckFailed(EvtCheckError::NestedEvent {
                        line: line_no,
                        open_event: open.id,
                        new_event: id,
                    }));
                }
                if !seen_ids.insert(id) {
                    return Err(EvtError::CheckFailed(EvtCheckError::DuplicateEvent {
                        line: line_no,
                        event_id: id,
                    }));
                }
                current = Some(EvtEvent {
                    id,
                    line: line_no,
                    conditions: Vec::new(),
                    actions: Vec::new(),
                    closed: false,
                });
            }
            "A" => {
                let Some(event) = current.as_mut() else {
                    return Err(EvtError::CheckFailed(EvtCheckError::LineOutsideEvent {
                        line: line_no,
                        kind: "A",
                    }));
                };
                let verb = tokens.next().unwrap_or_default().to_owned();
                let args = tokens.map(str::to_owned).collect();
                event.conditions.push(EvtStatement {
                    line: line_no,
                    verb,
                    args,
                });
            }
            "E" => {
                let Some(event) = current.as_mut() else {
                    return Err(EvtError::CheckFailed(EvtCheckError::LineOutsideEvent {
                        line: line_no,
                        kind: "E",
                    }));
                };
                let verb = tokens.next().unwrap_or_default().to_owned();
                let args = tokens.map(str::to_owned).collect();
                event.actions.push(EvtStatement {
                    line: line_no,
                    verb,
                    args,
                });
            }
            "END" => {
                let Some(mut event) = current.take() else {
                    return Err(EvtError::CheckFailed(EvtCheckError::LineOutsideEvent {
                        line: line_no,
                        kind: "END",
                    }));
                };
                event.closed = true;
                events.push(event);
            }
            // 51r §3.1: any other first token is ignored.
            _ => {}
        }
    }

    // 51r §3.1: a file that ends with an event still open is accepted.
    if let Some(event) = current {
        events.push(event);
    }

    Ok(Evt {
        events,
        comment_count,
    })
}
