//! A read-only reader of SQLite 3 database files and their write-ahead logs, so Pop can read browser history.
//!
//! It follows sqlite.org/fileformat2.html: the header, table b-trees with overflow pages, records, and the WAL's
//! committed frames. A damaged file gives an error, never a panic or an endless walk.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// A value read from a record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Value {
    /// The number of an integer value.
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Integer(n) => Some(*n),
            _ => None,
        }
    }

    /// The text of a text value.
    #[cfg(test)]
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// A database's pages as they stand after its last committed transaction.
pub(crate) struct Database {
    main: Vec<u8>,
    /// The latest committed copy of each page the write-ahead log holds.
    wal: HashMap<u32, Vec<u8>>,
    page_size: usize,
    /// The page size less the bytes reserved at the end of each page.
    usable: usize,
    pages: u32,
    encoding: Encoding,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

/// Deepest table b-tree read; SQLite itself stops at 20.
const MAX_DEPTH: usize = 20;
const MAGIC: &[u8; 16] = b"SQLite format 3\0";
const WAL_MAGIC: u32 = 0x377f_0682;
const WAL_VERSION: u32 = 3_007_000;
const WAL_HEADER: usize = 32;
const FRAME_HEADER: usize = 24;

impl Database {
    /// A database from the bytes of its main file and, when there is one, its `-wal` file. A log that does not
    /// belong to the file or holds no committed transaction is ignored, as SQLite would.
    pub(crate) fn open(main: Vec<u8>, wal: Option<&[u8]>) -> Result<Self, String> {
        if main.len() < 100 || &main[..16] != MAGIC {
            return Err("not a SQLite 3 database".into());
        }
        let page_size = match u16::from_be_bytes([main[16], main[17]]) {
            1 => 65536,
            n => usize::from(n),
        };
        if !(512..=65536).contains(&page_size) || !page_size.is_power_of_two() {
            return Err(format!("page size {page_size} is not valid"));
        }
        let (wal, committed) = wal.and_then(|wal| read_wal(wal, page_size)).unwrap_or_default();
        let first = wal.get(&1).map_or(&main[..], Vec::as_slice);
        let usable = page_size - usize::from(first[20]);
        if usable < 480 {
            return Err(format!("{} reserved bytes leave too little of each page", first[20]));
        }
        let encoding = match be32(first, 56) {
            0 | 1 => Encoding::Utf8,
            2 => Encoding::Utf16Le,
            3 => Encoding::Utf16Be,
            n => return Err(format!("text encoding {n} is not valid")),
        };
        let in_file = u32::try_from(main.len() / page_size).unwrap_or(u32::MAX);
        let declared = match committed {
            0 if be32(&main, 28) != 0 && be32(&main, 24) == be32(&main, 92) => be32(&main, 28),
            0 => in_file,
            size => size,
        };
        // Pages past both files cannot be read, so they need no room in the walk's visited set either.
        let present = in_file.max(wal.keys().copied().max().unwrap_or(0));
        Ok(Self { main, wal, page_size, usable, pages: declared.min(present), encoding })
    }

    /// Reads the database at `path` and its `<path>-wal` when present. Both are read in place (Windows lets other
    /// programs keep them open meanwhile); a checkpoint between the two reads can make the copy inconsistent, which
    /// shows as an error.
    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        let main = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let mut wal_path = path.as_os_str().to_owned();
        wal_path.push("-wal");
        let wal = fs::read(wal_path).ok();
        Self::open(main, wal.as_deref())
    }

    /// The `columns` of every row of `table`, in rowid order. `rowid` (or `_rowid_`, `oid`) and an INTEGER PRIMARY
    /// KEY column give the rowid, a virtual generated column gives NULL, and a column a record lacks (added later
    /// with ALTER TABLE) gives its DEFAULT when that is a plain literal, else NULL.
    pub(crate) fn rows(&self, table: &str, columns: &[&str]) -> Result<Vec<Vec<Value>>, String> {
        let (root, sql) = self.table(table)?;
        let defined = parse_table(&sql)?;
        let sources = columns.iter().map(|name| source(&defined, table, name)).collect::<Result<Vec<_>, _>>()?;
        let mut rows = Vec::new();
        let mut types = Vec::new();
        self.walk(root, |rowid, payload| {
            rows.push(self.record(&payload, rowid, &sources, &mut types)?);
            Ok(())
        })?;
        Ok(rows)
    }

    /// The root page and CREATE TABLE statement of `table`, from the schema on page 1.
    fn table(&self, table: &str) -> Result<(u32, String), String> {
        let sources = [
            Source::Field { index: 0, real: false, default: Value::Null },
            Source::Field { index: 1, real: false, default: Value::Null },
            Source::Field { index: 3, real: false, default: Value::Null },
            Source::Field { index: 4, real: false, default: Value::Null },
        ];
        let mut found = None;
        let mut types = Vec::new();
        self.walk(1, |rowid, payload| {
            if found.is_some() {
                return Ok(());
            }
            let row = self.record(&payload, rowid, &sources, &mut types)?;
            if let [Value::Text(kind), Value::Text(name), root, Value::Text(sql)] = &row[..]
                && kind == "table"
                && name.eq_ignore_ascii_case(table)
            {
                let root = root.as_i64().and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0);
                found = Some(root.map(|root| (root, sql.clone())).ok_or(format!("table {table} has no root page")));
            }
            Ok(())
        })?;
        found.unwrap_or_else(|| Err(format!("no table {table}")))
    }

    /// Page `number` (counting from 1): the log's latest committed copy, else the main file's.
    fn page(&self, number: u32) -> Result<&[u8], String> {
        if number == 0 || number > self.pages {
            return Err(format!("page {number} is out of range"));
        }
        if let Some(page) = self.wal.get(&number) {
            return Ok(page);
        }
        let start = (number as usize - 1) * self.page_size;
        self.main.get(start..start + self.page_size).ok_or_else(|| format!("page {number} is missing"))
    }

    /// Calls `visit` with the rowid and payload of each cell of the table b-tree at `root`, in rowid order.
    fn walk(&self, root: u32, mut visit: impl FnMut(i64, Cow<[u8]>) -> Result<(), String>) -> Result<(), String> {
        let mut seen = vec![false; self.pages as usize + 1];
        let mut stack = vec![(root, 0)];
        while let Some((number, depth)) = stack.pop() {
            if depth > MAX_DEPTH {
                return Err("b-tree is too deep".into());
            }
            let page = self.page(number)?;
            if std::mem::replace(&mut seen[number as usize], true) {
                return Err(format!("page {number} is reached twice"));
            }
            let header = if number == 1 { 100 } else { 0 };
            let kind = page[header];
            let cells = usize::from(be16(page, header + 3));
            let pointers = header + if kind == 0x05 { 12 } else { 8 };
            if pointers + 2 * cells > self.usable {
                return Err(format!("page {number} claims too many cells"));
            }
            let cell = |i: usize| usize::from(be16(page, pointers + 2 * i));
            match kind {
                0x05 => {
                    stack.push((be32(page, header + 8), depth + 1));
                    for i in (0..cells).rev() {
                        let at = cell(i);
                        let child = page.get(at..at + 4).ok_or(format!("cell {i} of page {number} is outside it"))?;
                        stack.push((be32(child, 0), depth + 1));
                    }
                }
                0x0D => {
                    for i in 0..cells {
                        let (rowid, payload) = self.leaf_cell(page, cell(i))?;
                        visit(rowid, payload)?;
                    }
                }
                _ => return Err(format!("page {number} is not a table b-tree page")),
            }
        }
        Ok(())
    }

    /// The rowid and whole payload of the table leaf cell at `at`, following its overflow pages.
    fn leaf_cell<'a>(&self, page: &'a [u8], at: usize) -> Result<(i64, Cow<'a, [u8]>), String> {
        let (size, next) = varint(page, at)?;
        let (rowid, start) = varint(page, next)?;
        let usable = self.usable;
        // A payload cannot be larger than every page together; this also bounds the allocation below.
        if size > u64::from(self.pages) * usable as u64 {
            return Err(format!("payload of {size} bytes is too large"));
        }
        let size = size as usize;
        let max_local = usable - 35;
        let min_local = (usable - 12) * 32 / 255 - 23;
        let local = if size <= max_local {
            size
        } else {
            let k = min_local + (size - min_local) % (usable - 4);
            if k <= max_local { k } else { min_local }
        };
        let end = start + local;
        let here = page.get(start..end).ok_or("cell runs past its page")?;
        if local == size {
            return Ok((rowid as i64, Cow::Borrowed(here)));
        }
        let mut payload = Vec::with_capacity(size);
        payload.extend_from_slice(here);
        let mut overflow = be32(page.get(end..end + 4).ok_or("cell runs past its page")?, 0);
        while payload.len() < size {
            let page = self.page(overflow)?;
            let take = (usable - 4).min(size - payload.len());
            payload.extend_from_slice(&page[4..4 + take]);
            overflow = be32(page, 0);
        }
        Ok((rowid as i64, Cow::Owned(payload)))
    }

    /// The `sources` of one record. `types` is scratch space for its serial types, kept between records.
    fn record(
        &self,
        payload: &[u8],
        rowid: i64,
        sources: &[Source],
        types: &mut Vec<(u64, usize)>,
    ) -> Result<Vec<Value>, String> {
        let wanted =
            sources.iter().filter_map(|s| if let Source::Field { index, .. } = s { Some(index + 1) } else { None });
        let needed = wanted.max().unwrap_or(0);
        types.clear();
        let (header, mut at) = varint(payload, 0)?;
        let header = usize::try_from(header).ok().filter(|&h| h <= payload.len()).ok_or("record header is too long")?;
        let mut body = header;
        while at < header && types.len() < needed {
            let (kind, next) = varint(payload, at)?;
            types.push((kind, body));
            body = body.checked_add(serial_size(kind)?).ok_or("record is too long")?;
            at = next;
        }
        sources
            .iter()
            .map(|source| match source {
                Source::Rowid => Ok(Value::Integer(rowid)),
                Source::Null => Ok(Value::Null),
                Source::Field { index, real, default } => match types.get(*index) {
                    None => Ok(default.clone()),
                    Some(&(kind, at)) => match self.value(kind, payload, at)? {
                        Value::Integer(n) if *real => Ok(Value::Real(n as f64)),
                        value => Ok(value),
                    },
                },
            })
            .collect()
    }

    /// The value of serial type `kind` stored at `at` in `payload`.
    fn value(&self, kind: u64, payload: &[u8], at: usize) -> Result<Value, String> {
        let size = serial_size(kind)?;
        let bytes =
            at.checked_add(size).and_then(|end| payload.get(at..end)).ok_or("record is shorter than its header")?;
        Ok(match kind {
            0 => Value::Null,
            1..=6 => {
                let fill = if bytes[0] & 0x80 != 0 { 0xff } else { 0 };
                let mut wide = [fill; 8];
                wide[8 - size..].copy_from_slice(bytes);
                Value::Integer(i64::from_be_bytes(wide))
            }
            7 => Value::Real(f64::from_be_bytes(bytes.try_into().map_err(|_| "bad real")?)),
            8 => Value::Integer(0),
            9 => Value::Integer(1),
            n if n % 2 == 0 => Value::Blob(bytes.to_vec()),
            _ => Value::Text(self.text(bytes)),
        })
    }

    /// Stored text in the database's encoding, with U+FFFD for anything malformed.
    fn text(&self, bytes: &[u8]) -> String {
        let units = |big: bool| {
            bytes.as_chunks::<2>().0.iter().map(
                move |&pair| {
                    if big { u16::from_be_bytes(pair) } else { u16::from_le_bytes(pair) }
                },
            )
        };
        let decode = |big: bool| -> String {
            char::decode_utf16(units(big)).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
        };
        match self.encoding {
            Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Encoding::Utf16Le => decode(false),
            Encoding::Utf16Be => decode(true),
        }
    }
}

/// The bytes a value of serial type `kind` takes in a record's body.
fn serial_size(kind: u64) -> Result<usize, String> {
    Ok(match kind {
        0 | 8 | 9 => 0,
        1..=4 => kind as usize,
        5 => 6,
        6 | 7 => 8,
        10 | 11 => return Err(format!("serial type {kind} is reserved")),
        n => usize::try_from((n - 12) / 2).map_err(|_| "value is too long")?,
    })
}

/// The latest committed copy of each page in a write-ahead log, and the database's size in pages after the last
/// commit; None when the log is not valid for `page_size` or commits nothing.
fn read_wal(wal: &[u8], page_size: usize) -> Option<(HashMap<u32, Vec<u8>>, u32)> {
    if wal.len() < WAL_HEADER {
        return None;
    }
    let magic = be32(wal, 0);
    if magic & !1 != WAL_MAGIC || be32(wal, 4) != WAL_VERSION || be32(wal, 8) as usize != page_size {
        return None;
    }
    let big = magic & 1 == 1;
    let mut sum = checksum(big, &wal[..24], (0, 0));
    if sum != (be32(wal, 24), be32(wal, 28)) {
        return None;
    }
    let salts = &wal[16..24];
    let frame = FRAME_HEADER + page_size;
    let mut pending = Vec::new();
    let mut committed = HashMap::new();
    let mut size = 0;
    let mut at = WAL_HEADER;
    while let Some(bytes) = wal.get(at..at + frame) {
        let (header, page) = bytes.split_at(FRAME_HEADER);
        let number = be32(header, 0);
        if number == 0 || &header[8..16] != salts {
            break;
        }
        sum = checksum(big, page, checksum(big, &header[..8], sum));
        if sum != (be32(header, 16), be32(header, 20)) {
            break;
        }
        pending.push((number, page));
        let commit = be32(header, 4);
        if commit != 0 {
            committed.extend(pending.drain(..));
            size = commit;
        }
        at += frame;
    }
    (size != 0).then(|| (committed.into_iter().map(|(number, page)| (number, page.to_vec())).collect(), size))
}

/// The log's cumulative checksum of `data` (a multiple of 8 bytes), continuing from `sum`.
fn checksum(big: bool, data: &[u8], (mut s0, mut s1): (u32, u32)) -> (u32, u32) {
    let word = |bytes: [u8; 4]| if big { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) };
    for pair in data.as_chunks::<4>().0.as_chunks::<2>().0 {
        s0 = s0.wrapping_add(word(pair[0])).wrapping_add(s1);
        s1 = s1.wrapping_add(word(pair[1])).wrapping_add(s0);
    }
    (s0, s1)
}

/// A variable-length integer at `at`: its value and the position after it.
fn varint(bytes: &[u8], at: usize) -> Result<(u64, usize), String> {
    let mut value = 0u64;
    for i in 0..8 {
        let byte = *bytes.get(at + i).ok_or("integer runs past its page")?;
        value = (value << 7) | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Ok((value, at + i + 1));
        }
    }
    let last = *bytes.get(at + 8).ok_or("integer runs past its page")?;
    Ok(((value << 8) | u64::from(last), at + 9))
}

/// The big-endian u16 at `at`; callers keep `at + 2` within `bytes`.
fn be16(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

/// The big-endian u32 at `at`; callers keep `at + 4` within `bytes`.
fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Where a requested column's value comes from.
#[derive(Debug, PartialEq)]
enum Source {
    Rowid,
    /// A virtual generated column, which records do not store.
    Null,
    /// The `index`th value of the record; `real` columns turn stored integers back into reals, and records written
    /// before the column was added give `default`.
    Field {
        index: usize,
        real: bool,
        default: Value,
    },
}

/// A column of a CREATE TABLE statement.
#[derive(Debug, PartialEq)]
struct Column {
    name: String,
    /// An INTEGER PRIMARY KEY: the rowid under another name.
    rowid: bool,
    /// Whether its type is exactly INTEGER, so a table's PRIMARY KEY of this column alone makes it the rowid.
    integer: bool,
    /// Whether records hold it (every column but a virtual generated one).
    stored: bool,
    /// REAL affinity.
    real: bool,
    default: Value,
}

fn source(columns: &[Column], table: &str, name: &str) -> Result<Source, String> {
    let Some(position) = columns.iter().position(|c| c.name.eq_ignore_ascii_case(name)) else {
        if ["rowid", "_rowid_", "oid"].iter().any(|r| r.eq_ignore_ascii_case(name)) {
            return Ok(Source::Rowid);
        }
        return Err(format!("no column {name} in {table}"));
    };
    let column = &columns[position];
    Ok(if column.rowid {
        Source::Rowid
    } else if !column.stored {
        Source::Null
    } else {
        let index = columns[..position].iter().filter(|c| c.stored).count();
        Source::Field { index, real: column.real, default: column.default.clone() }
    })
}

/// A token of SQL.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// A keyword, bare name or number.
    Word(String),
    /// A name in "double quotes", [brackets] or `backticks`.
    Quoted(String),
    /// A 'string'.
    Text(String),
    Symbol(char),
}

impl Token {
    fn is(&self, keyword: &str) -> bool {
        matches!(self, Token::Word(word) if word.eq_ignore_ascii_case(keyword))
    }

    fn name(&self) -> Option<&str> {
        match self {
            Token::Word(name) | Token::Quoted(name) | Token::Text(name) => Some(name),
            Token::Symbol(_) => None,
        }
    }
}

fn tokens(sql: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = sql.chars().peekable();
    let quoted = |chars: &mut std::iter::Peekable<std::str::Chars>, close: char, doubled: bool| {
        let mut text = String::new();
        loop {
            match chars.next() {
                None => return Err("unterminated quote".to_string()),
                Some(c) if c == close => {
                    if doubled && chars.peek() == Some(&close) {
                        chars.next();
                        text.push(close);
                    } else {
                        return Ok(text);
                    }
                }
                Some(c) => text.push(c),
            }
        }
    };
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '-' if chars.peek() == Some(&'-') => {
                chars.by_ref().find(|&c| c == '\n');
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '"' => tokens.push(Token::Quoted(quoted(&mut chars, '"', true)?)),
            '`' => tokens.push(Token::Quoted(quoted(&mut chars, '`', true)?)),
            '[' => tokens.push(Token::Quoted(quoted(&mut chars, ']', false)?)),
            '\'' => tokens.push(Token::Text(quoted(&mut chars, '\'', true)?)),
            c if c.is_alphanumeric() || c == '_' || c == '$' || !c.is_ascii() => {
                let number = c.is_ascii_digit();
                let mut word = c.to_string();
                while let Some(&next) = chars.peek() {
                    let exponent = number && matches!(next, '+' | '-') && word.ends_with(['e', 'E']);
                    if next.is_alphanumeric()
                        || next == '_'
                        || next == '$'
                        || !next.is_ascii()
                        || (number && next == '.')
                        || exponent
                    {
                        word.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push(Token::Word(word));
            }
            c => tokens.push(Token::Symbol(c)),
        }
    }
    Ok(tokens)
}

/// Words that end a column's type name and start its constraints.
const CONSTRAINTS: [&str; 11] =
    ["CONSTRAINT", "PRIMARY", "NOT", "NULL", "UNIQUE", "CHECK", "DEFAULT", "COLLATE", "REFERENCES", "GENERATED", "AS"];
/// Words that start a table constraint rather than a column.
const TABLE_CONSTRAINTS: [&str; 5] = ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"];

/// The columns of a CREATE TABLE statement; an error for a table without rowids.
fn parse_table(sql: &str) -> Result<Vec<Column>, String> {
    let tokens = tokens(sql)?;
    let open = tokens.iter().position(|t| *t == Token::Symbol('(')).ok_or("no column list")?;
    let mut parts = vec![Vec::new()];
    let mut depth = 0;
    let mut close = None;
    for (i, token) in tokens.iter().enumerate().skip(open + 1) {
        match token {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') if depth == 0 => {
                close = Some(i);
                break;
            }
            Token::Symbol(')') => depth -= 1,
            Token::Symbol(',') if depth == 0 => {
                parts.push(Vec::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut().expect("parts starts with one").push(token.clone());
    }
    let close = close.ok_or("unbalanced parentheses")?;
    if tokens[close..].windows(2).any(|pair| pair[0].is("WITHOUT") && pair[1].is("ROWID")) {
        return Err("table has no rowids".into());
    }
    let mut columns = Vec::new();
    let mut key = None;
    for part in &parts {
        let Some(first) = part.first() else { return Err("empty column definition".into()) };
        if TABLE_CONSTRAINTS.iter().any(|k| first.is(k)) {
            if let Some(at) =
                part.windows(3).position(|t| t[0].is("PRIMARY") && t[1].is("KEY") && t[2] == Token::Symbol('('))
            {
                let inside = &part[at + 3..];
                let end = inside.iter().position(|t| *t == Token::Symbol(')')).unwrap_or(inside.len());
                let single = !inside[..end].contains(&Token::Symbol(','));
                key = inside.first().filter(|_| single).and_then(Token::name).map(str::to_string);
            }
            continue;
        }
        columns.push(column(part)?);
    }
    if let Some(key) = key
        && let Some(column) = columns.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&key))
    {
        column.rowid = column.integer;
    }
    Ok(columns)
}

fn column(part: &[Token]) -> Result<Column, String> {
    let name = part[0].name().ok_or("column without a name")?.to_string();
    let mut type_words = Vec::new();
    let mut i = 1;
    while let Some(token) = part.get(i) {
        match token {
            Token::Word(word) if !CONSTRAINTS.iter().any(|k| token.is(k)) => type_words.push(word.to_ascii_uppercase()),
            Token::Symbol('(') => i = skip_group(part, i),
            _ => break,
        }
        i += 1;
    }
    let kind = type_words.join(" ");
    let mut primary = false;
    let mut descending = false;
    let mut generated = false;
    let mut stored_generated = false;
    let mut default = Value::Null;
    while let Some(token) = part.get(i) {
        if token.is("PRIMARY") && part.get(i + 1).is_some_and(|t| t.is("KEY")) {
            primary = true;
            descending = part.get(i + 2).is_some_and(|t| t.is("DESC"));
        } else if token.is("DEFAULT") {
            default = literal(&part[i + 1..]);
        } else if token.is("AS") {
            generated = true;
        } else if token.is("STORED") {
            stored_generated = true;
        } else if *token == Token::Symbol('(') {
            i = skip_group(part, i);
        }
        i += 1;
    }
    let real = !kind.contains("INT") && ["REAL", "FLOA", "DOUB"].iter().any(|r| kind.contains(r));
    Ok(Column {
        name,
        rowid: kind == "INTEGER" && primary && !descending,
        integer: kind == "INTEGER",
        stored: !generated || stored_generated,
        real,
        default,
    })
}

/// The position of the `)` closing the `(` at `open`, or the end.
fn skip_group(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (i, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// A DEFAULT's value when it is a plain literal; NULL for an expression.
fn literal(tokens: &[Token]) -> Value {
    let (sign, rest) = match tokens.first() {
        Some(Token::Symbol('-')) => ("-", &tokens[1..]),
        Some(Token::Symbol('+')) => ("", &tokens[1..]),
        _ => ("", tokens),
    };
    match rest.first() {
        Some(Token::Text(text) | Token::Quoted(text)) if sign.is_empty() => Value::Text(text.clone()),
        Some(Token::Word(word)) if word.starts_with(|c: char| c.is_ascii_digit() || c == '.') => {
            let number = format!("{sign}{word}");
            match number.parse::<i64>() {
                Ok(n) => Value::Integer(n),
                Err(_) => number.parse::<f64>().map_or(Value::Null, Value::Real),
            }
        }
        Some(word) if sign.is_empty() && word.is("TRUE") => Value::Integer(1),
        Some(word) if sign.is_empty() && word.is("FALSE") => Value::Integer(0),
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("pop/fixtures").join(name)).unwrap()
    }

    fn database(name: &str) -> Database {
        Database::open(fixture(name), None).unwrap()
    }

    fn text(s: &str) -> Value {
        Value::Text(s.to_string())
    }

    /// The type of the root page of `table`.
    fn root_kind(database: &Database, table: &str) -> u8 {
        let (root, _) = database.table(table).unwrap();
        database.page(root).unwrap()[0]
    }

    /// Firefox's places with the log rewritten by `change` before it is read.
    fn places_with(change: impl FnOnce(&mut Vec<u8>)) -> Database {
        let mut wal = fixture("firefox-places.sqlite-wal");
        change(&mut wal);
        Database::open(fixture("firefox-places.sqlite"), Some(&wal)).unwrap()
    }

    fn place_count_and_first_title(database: &Database) -> (usize, Value) {
        let rows = database.rows("moz_places", &["id", "title"]).unwrap();
        (rows.len(), rows[0][1].clone())
    }

    #[test]
    fn reads_chrome_history_across_interior_and_overflow_pages() {
        let database =
            Database::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("pop/fixtures/chrome-history.sqlite")).unwrap();
        assert_eq!(root_kind(&database, "urls"), 0x05);
        let rows = database
            .rows("urls", &["id", "url", "title", "visit_count", "last_visit_time", "hidden", "rowid"])
            .unwrap();
        assert_eq!(rows.len(), 3000);
        assert!(rows.iter().enumerate().all(|(i, row)| row[0] == Value::Integer(i as i64 + 1) && row[6] == row[0]));
        assert_eq!(
            rows[0],
            vec![
                Value::Integer(1),
                text("https://mochi.example/"),
                text("Mochi \u{2014} \u{9905} \u{1f361}"),
                Value::Integer(1000),
                Value::Integer((1_700_000_001 + 11_644_473_600) * 1_000_000),
                Value::Integer(0),
                Value::Integer(1),
            ]
        );
        assert_eq!(rows[2][5], Value::Integer(1));
        assert_eq!(rows[99][2], Value::Text(format!("Long {}", "x".repeat(5000))));
        assert_eq!(rows[199][2], Value::Text(format!("Long {}", "y".repeat(20000))));
        assert_eq!(rows[299][2], Value::Text("\u{fc}".repeat(3000)));
        assert_eq!(rows[2999][1..4], [text("https://site90.example/page/3000"), text("Page 3000"), Value::Integer(0)]);
    }

    #[test]
    fn reads_committed_frames_of_the_log_over_the_main_file() {
        let main = database("firefox-places.sqlite");
        assert_eq!(place_count_and_first_title(&main), (100, text("Mochi")));
        assert!(main.pages < 33);

        let both = places_with(|_| {});
        assert_eq!(both.pages, 33);
        assert_eq!(place_count_and_first_title(&both), (300, text("Mochi (updated in WAL)")));
        let rows = both.rows("moz_places", &["id", "url", "visit_count", "last_visit_date"]).unwrap();
        assert_eq!(
            rows[299],
            [
                Value::Integer(300),
                text("https://wal300.example/"),
                Value::Integer(2),
                Value::Integer(1_700_000_300_000_000)
            ]
        );
        assert_eq!(rows[2][3], Value::Null);
        let marks: Vec<i64> =
            both.rows("moz_bookmarks", &["id"]).unwrap().iter().map(|row| row[0].as_i64().unwrap()).collect();
        assert_eq!(marks, (1..=12).chain(14..=18).collect::<Vec<_>>());
    }

    #[test]
    fn ignores_frames_after_the_last_valid_commit() {
        let frame = 24 + 1024;
        // Without the last frame, the last transaction (deleting bookmark 13) never committed.
        let cut = places_with(|wal| wal.truncate(wal.len() - frame));
        assert_eq!(place_count_and_first_title(&cut), (300, text("Mochi (updated in WAL)")));
        assert_eq!(cut.rows("moz_bookmarks", &["id"]).unwrap().len(), 18);
        // A damaged frame ends the log there, as does a frame from an older log.
        let last = |wal: &mut Vec<u8>| wal.len() - frame;
        let damaged = places_with(|wal| {
            let at = last(wal) + 500;
            wal[at] ^= 1;
        });
        assert_eq!(damaged.rows("moz_bookmarks", &["id"]).unwrap().len(), 18);
        let stale = places_with(|wal| {
            let at = last(wal) + 8;
            wal[at] ^= 1;
        });
        assert_eq!(stale.rows("moz_bookmarks", &["id"]).unwrap().len(), 18);
        // The 20th frame commits the first transaction; damage in the second leaves only the first.
        let first = places_with(|wal| {
            let at = WAL_HEADER + 20 * frame + 30;
            wal[at] ^= 1;
        });
        assert_eq!(place_count_and_first_title(&first), (300, text("Mochi")));
    }

    #[test]
    fn ignores_a_log_that_does_not_belong() {
        let broken_header = places_with(|wal| wal[16] ^= 1);
        assert_eq!(place_count_and_first_title(&broken_header), (100, text("Mochi")));
        let other_size = places_with(|wal| wal[10] = 0x08);
        assert_eq!(place_count_and_first_title(&other_size), (100, text("Mochi")));
        let empty = places_with(|wal| wal.truncate(WAL_HEADER));
        assert_eq!(place_count_and_first_title(&empty), (100, text("Mochi")));
    }

    #[test]
    fn reads_big_endian_checksums() {
        let big = places_with(|wal| {
            wal[3] = 0x83;
            let mut sum = checksum(true, &wal[..24], (0, 0));
            wal[24..28].copy_from_slice(&sum.0.to_be_bytes());
            wal[28..32].copy_from_slice(&sum.1.to_be_bytes());
            let frame = 24 + 1024;
            for at in (WAL_HEADER..wal.len()).step_by(frame) {
                sum = checksum(true, &wal[at + 24..at + frame], checksum(true, &wal[at..at + 8], sum));
                wal[at + 16..at + 20].copy_from_slice(&sum.0.to_be_bytes());
                wal[at + 20..at + 24].copy_from_slice(&sum.1.to_be_bytes());
            }
        });
        assert_eq!(place_count_and_first_title(&big), (300, text("Mochi (updated in WAL)")));
        // The same log claiming little-endian words fails its header checksum.
        let mixed = places_with(|wal| wal[3] = 0x83);
        assert_eq!(place_count_and_first_title(&mixed), (100, text("Mochi")));
    }

    #[test]
    fn reads_utf16_little_endian_three_levels_deep() {
        let database = database("utf16le.sqlite");
        assert_eq!(database.encoding, Encoding::Utf16Le);
        assert_eq!(database.page_size, 512);
        let (root, _) = database.table("words").unwrap();
        let child = be32(database.page(root).unwrap(), 8);
        assert_eq!(database.page(child).unwrap()[0], 0x05);
        let rows = database.rows("WORDS", &["n", "word"]).unwrap();
        assert_eq!(rows.len(), 2000);
        assert!(rows.iter().enumerate().all(|(i, row)| row[0] == Value::Integer(i as i64 + 1)));
        assert_eq!(rows[1499][1], text("w\u{f6}rd 1500"));
    }

    #[test]
    fn reads_every_serial_type_and_odd_column_definitions() {
        let database = database("misc-utf16be.sqlite");
        assert_eq!(database.encoding, Encoding::Utf16Be);
        let columns =
            ["quoted \"name\"", "bracket col", "back tick", "b", "n", "v", "key", "after", "later", "neg", "_rowid_"];
        let rows = database.rows("odd \"table\"", &columns).unwrap();
        assert_eq!(rows.len(), 8);
        let i = Value::Integer;
        assert_eq!(
            rows[0],
            [
                text("zero"),
                i(0),
                Value::Real(1.5),
                Value::Blob(vec![0, 1, 255]),
                Value::Null,
                Value::Null,
                i(1),
                text("a"),
                text("later"),
                i(-5),
                i(1)
            ]
        );
        assert_eq!(rows[1][..5], [text("one"), i(1), Value::Real(2.0), Value::Blob(Vec::new()), i(127)]);
        assert_eq!(rows[2][1..5], [i(-129), Value::Real(-0.25), Value::Null, i(32767)]);
        let integers: Vec<_> = rows[3..7].iter().map(|row| (row[1].clone(), row[4].clone())).collect();
        assert_eq!(
            integers,
            [
                (i(8_388_607), i(-8_388_608)),
                (i(2_147_483_647), i(-2_147_483_648)),
                (i(140_737_488_355_327), i(-140_737_488_355_328)),
                (i(i64::MAX), i(i64::MIN)),
            ]
        );
        assert_eq!(rows[7][6..], [i(8), Value::Null, Value::Null, i(9), i(8)]);
        assert_eq!(
            database.rows("descending", &["id", "rowid", "t"]).unwrap(),
            [[i(42), i(1), text("kept in the record")]]
        );
        assert!(database.rows("plain", &["k"]).unwrap_err().contains("no rowids"));
        assert!(database.rows("missing", &["k"]).is_err());
        assert!(database.rows("descending", &["nope"]).is_err());
    }

    #[test]
    fn reads_a_page_size_stored_as_one() {
        let database = database("page-65536.sqlite");
        assert_eq!(database.page_size, 65536);
        let rows = database.rows("t", &["id", "text"]).unwrap();
        let ids: Vec<_> = rows.iter().map(|row| row[0].as_i64().unwrap()).collect();
        assert_eq!(ids, (1..=10).map(|n| n * 10).collect::<Vec<_>>());
        assert_eq!(rows[9][1].as_str(), Some("row 10"));
    }

    #[test]
    fn refuses_damaged_files_without_panicking() {
        assert!(Database::open(b"not a database".to_vec(), None).is_err());
        let mut short = fixture("utf16le.sqlite");
        short.truncate(100);
        assert!(Database::open(short, None).and_then(|d| d.rows("words", &["n"])).is_err());
        let mut odd_size = fixture("utf16le.sqlite");
        odd_size[16..18].copy_from_slice(&700u16.to_be_bytes());
        assert!(Database::open(odd_size, None).is_err());

        // An interior page whose last child is itself.
        let mut looped = fixture("utf16le.sqlite");
        let root = database("utf16le.sqlite").table("words").unwrap().0 as usize;
        let at = (root - 1) * 512 + 8;
        looped[at..at + 4].copy_from_slice(&(root as u32).to_be_bytes());
        let error = Database::open(looped, None).unwrap().rows("words", &["n"]).unwrap_err();
        assert!(error.contains("twice"), "{error}");

        // Flipped bytes anywhere give rows or an error, never a panic or a hang.
        for name in ["utf16le.sqlite", "misc-utf16be.sqlite", "firefox-places.sqlite"] {
            let original = fixture(name);
            let mut seed = 0x2545_f491_4f6c_dd1du64;
            for _ in 0..1500 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let mut bytes = original.clone();
                let at = (seed % bytes.len() as u64) as usize;
                bytes[at] ^= (seed >> 32) as u8 | 1;
                if let Ok(database) = Database::open(bytes, None) {
                    for table in ["words", "odd \"table\"", "moz_places"] {
                        let _ = database.rows(table, &["rowid"]);
                    }
                }
            }
        }
    }

    #[test]
    fn parses_column_definitions() {
        let columns = parse_table(
            "CREATE TABLE IF NOT EXISTS \"t(\" (a INTEGER PRIMARY KEY ASC, [b c] VARCHAR(10, 2) DEFAULT 'x' \
             REFERENCES o(id) ON DELETE CASCADE, `d` DOUBLE PRECISION DEFAULT -1.5e3, e DEFAULT (1 + 2), \
             f TEXT GENERATED ALWAYS AS (upper(b)) STORED, g AS (1), h DEFAULT TRUE)",
        )
        .unwrap();
        let summary: Vec<_> = columns.iter().map(|c| (c.name.as_str(), c.rowid, c.stored, c.real)).collect();
        assert_eq!(
            summary,
            [
                ("a", true, true, false),
                ("b c", false, true, false),
                ("d", false, true, true),
                ("e", false, true, false),
                ("f", false, true, false),
                ("g", false, false, false),
                ("h", false, true, false),
            ]
        );
        let defaults: Vec<_> = columns.iter().map(|c| c.default.clone()).collect();
        assert_eq!(
            defaults,
            [Value::Null, text("x"), Value::Real(-1500.0), Value::Null, Value::Null, Value::Null, Value::Integer(1)]
        );
        assert!(!parse_table("CREATE TABLE t (id INTEGER PRIMARY KEY DESC)").unwrap()[0].rowid);
        assert!(!parse_table("CREATE TABLE t (id INT PRIMARY KEY)").unwrap()[0].rowid);
        assert!(parse_table("CREATE TABLE t (id integer, PRIMARY KEY (\"ID\"))").unwrap()[0].rowid);
        assert!(!parse_table("CREATE TABLE t (id INTEGER, x, PRIMARY KEY (id, x))").unwrap()[0].rowid);
        assert!(parse_table("CREATE TABLE t (a, b) WITHOUT ROWID").is_err());
        assert!(parse_table("CREATE TABLE t (a, 'b").is_err());
        assert!(parse_table("CREATE TABLE t (a, (b)").is_err());
    }

    #[test]
    fn reads_varints() {
        assert_eq!(varint(&[0x7f], 0), Ok((0x7f, 1)));
        assert_eq!(varint(&[0x81, 0x00], 0), Ok((0x80, 2)));
        assert_eq!(varint(&[0xff; 9], 0), Ok((u64::MAX, 9)));
        assert!(varint(&[0x81], 0).is_err());
    }
}
